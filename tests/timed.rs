//! Effects that have a time, and effects on everything that lies below: in the frames of the finished film.
mod common;

use agentframes::app;
use agentframes::effects;
use agentframes::project::film::{self, Export};
use agentframes::project::history::Author;
use agentframes::project::{compile, variant, Project};
use common::filmed::*;
use common::{ffmpeg, write, TempDir};
use serde_json::{json, Value};

const W: usize = 320;
const H: usize = 180;
const DARK: Rgb = [20, 40, 90];
const LIGHT: Rgb = [230, 200, 60];

fn joined(mut value: Value, more: Value) -> Value {
    value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    value
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn opposite(color: Rgb) -> Rgb {
    color.map(|n| 255 - n)
}

/// The colour at a share of the way.
fn mixed(a: Rgb, b: Rgb, share: f64) -> Rgb {
    std::array::from_fn(|i| (f64::from(a[i]) * (1.0 - share) + f64::from(b[i]) * share).round() as u8)
}

fn mean(a: Rgb, b: Rgb) -> Rgb {
    mixed(a, b, 0.5)
}

fn rect(id: &str, [x, y, w, h]: [usize; 4], color: Rgb, more: Value) -> Value {
    joined(json!({ "id": id, "kind": "rect", "x": x, "y": y, "w": w, "h": h, "fill": hex(color) }), more)
}

fn ground(color: Rgb) -> Value {
    rect("ground", [0, 0, W, H], color, json!({}))
}

/// Turns the colours around, which is easy to see at every point.
fn invert(more: Value) -> Value {
    joined(json!({ "id": "turn", "kind": "invert" }), more)
}

fn adjust(id: &str, effect: Value, more: Value) -> Value {
    joined(json!({ "id": id, "kind": "adjust", "effects": [effect] }), more)
}

fn scenes(more: &[Value]) -> Value {
    let scene = |(i, more): (usize, &Value)| joined(json!({ "id": format!("s{i}"), "layout": "main", "length": 1 }), more.clone());
    json!(more.iter().enumerate().map(scene).collect::<Vec<_>>())
}

fn of_scene(element: Value) -> Value {
    json!({ "element": element })
}

#[track_caller]
fn seen(pictures: &[Picture], frame: usize, (x, y): (usize, usize), wanted: Rgb, what: &str) {
    let got = pictures[frame].pixel(x, y);
    assert!(got.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 5), "{what}, frame {frame} at {x}, {y}: {got:?} instead of {wanted:?}");
}

/// The film, and that nothing was found in it.
#[track_caller]
fn fine(p: &Project) -> Vec<Picture> {
    let (pictures, found) = export(p);
    assert_eq!(told(&found), []);
    pictures
}

/// The editor shows the same as the film at these frames.
#[track_caller]
fn same_in_the_editor(p: &Project, pictures: &[Picture], frames: &[usize]) {
    for frame in frames {
        let likeness = quick(p, *frame as f64 / 30.0).likeness(&pictures[*frame]);
        assert!(likeness > 27.0, "frame {frame}: {likeness:.1} dB");
    }
}

// ---------- An effect with a time

#[test]
fn an_effect_is_there_in_its_time_only() {
    let dir = TempDir::new();
    let time = json!({ "from": 0.5, "to": 1.5, "fade_in": 0.2, "fade_out": 0.4 });
    let film = |effects: Value| {
        // Its own time says nothing about when the effect starts.
        let own = rect("box", [40, 40, 100, 80], LIGHT, json!({ "from": 0.2, "effects": effects, "motion_blur": 180 }));
        project(&dir, (W, H), json!([ground(DARK), own]), json!({ "scenes": scenes(&[json!({ "length": 2 })]) }))
    };
    let (plain, p) = (fine(&film(json!([]))), film(json!([invert(time)])));
    let with = fine(&p);
    let (inside, turned) = ((90, 80), opposite(LIGHT));
    seen(&with, 3, inside, DARK, "before the element");
    seen(&with, 10, inside, LIGHT, "before the effect");
    seen(&with, 18, inside, mean(LIGHT, turned), "half in");
    seen(&with, 21, inside, turned, "in");
    seen(&with, 33, inside, turned, "still in");
    seen(&with, 39, inside, mean(LIGHT, turned), "half out");
    for n in (0..=15).chain(45..60) {
        assert!(with[n].rgb == plain[n].rgb, "frame {n} is that of a film without the effect");
    }
    let light: Vec<u8> = (15..=21).map(|n| with[n].pixel(90, 80)[0]).collect();
    assert!(light.windows(2).all(|two| two[1] < two[0]), "it comes step by step: {light:?}");
    seen(&with, 33, (20, 20), DARK, "beside the element");
    same_in_the_editor(&p, &with, &[10, 18, 33, 39, 50]);
}

#[test]
fn a_fade_without_a_time_is_that_of_the_element() {
    let dir = TempDir::new();
    let own = |effect: Value| rect("box", [40, 40, 100, 80], LIGHT, json!({ "from": 0.2, "to": 0.8, "effects": [invert(effect)] }));
    // In a group with a time of its own, from which both count.
    let inner = rect("inner", [0, 0, 60, 60], LIGHT, json!({ "effects": [invert(json!({ "from": 0.1, "to": 0.3 }))] }));
    let group = json!({ "id": "group", "kind": "group", "x": 200, "y": 40, "w": 60, "h": 60, "from": 0.5, "children": [inner] });
    let elements = json!([ground(DARK), own(json!({ "fade_in": 0.2, "fade_out": 0.2 })), group]);
    let p = project(&dir, (W, H), elements, json!({ "scenes": scenes(&[json!({})]) }));
    let pictures = fine(&p);
    let turned = opposite(LIGHT);
    for (frame, wanted) in
        [(5, DARK), (6, LIGHT), (9, mean(LIGHT, turned)), (12, turned), (18, turned), (21, mean(LIGHT, turned)), (24, DARK)]
    {
        seen(&pictures, frame, (90, 80), wanted, "the element");
    }
    for (frame, wanted) in [(14, DARK), (15, LIGHT), (17, LIGHT), (18, turned), (23, turned), (24, LIGHT)] {
        seen(&pictures, frame, (230, 70), wanted, "in the group");
    }
    // Fades that are longer than the element share its time.
    let p = project(
        &dir,
        (W, H),
        json!([ground(DARK), own(json!({ "fade_in": 3, "fade_out": 1 }))]),
        json!({ "scenes": scenes(&[json!({})]) }),
    );
    let pictures = fine(&p);
    // 18 frames, of which it comes in 13.5 and goes in 4.5.
    seen(&pictures, 6 + 9, (90, 80), mixed(LIGHT, turned, 9.0 / 13.5), "on its way");
    seen(&pictures, 6 + 17, (90, 80), mixed(LIGHT, turned, 1.0 / 4.5), "on its way back");
}

#[test]
fn keyframes_of_an_effect_work_inside_of_its_time() {
    let dir = TempDir::new();
    let bright = json!({ "id": "light", "kind": "brightness", "from": 0.3, "to": 0.7 });
    let tracks = json!({ "light.amount": [[0, 0, "none"], [1, 1, "none"]] });
    let own = |effects: Value| {
        rect("box", [40, 40, 100, 80], [100; 3], json!({ "effects": [effects], "motion": [{ "id": "up", "tracks": tracks }] }))
    };
    let film = |effect: Value| project(&dir, (W, H), json!([ground(DARK), own(effect)]), json!({ "scenes": scenes(&[json!({})]) }));
    let timed = fine(&film(bright.clone()));
    let mut always = bright;
    ["from", "to"].iter().for_each(|key| drop(always.as_object_mut().unwrap().remove(*key)));
    let always = fine(&film(always));
    for n in 0..30 {
        if (9..21).contains(&n) {
            assert!(timed[n].rgb == always[n].rgb, "frame {n}: the value goes on from where it is");
        } else {
            seen(&timed, n, (90, 80), [100; 3], "without it");
        }
    }
    assert!(timed[20].pixel(90, 80)[0] > timed[9].pixel(90, 80)[0] + 30);
}

/// Without an effect, with it, and half way between.
#[test]
fn every_effect_comes_and_goes_smoothly() {
    let dir = TempDir::new();
    let graph = "gradients=s=400x260:c0=#1d3557:c1=#f1c27d:c2=#e63946:x0=0:y0=0:x1=400:y1=260:nb_colors=3,drawbox=60:50:90:70:white:fill,drawbox=230:120:110:90:#0b132b:fill";
    ffmpeg(&["-f", "lavfi", "-i", graph, "-frames:v", "1", dir.join("photo.png").to_str().unwrap()]);
    let photo = json!({ "id": "photo", "kind": "image", "src": "photo.png", "x": 60, "y": 25, "w": 200, "h": 130, "rotation": 4 });
    let names: Vec<&str> = effects::all().map(|spec| spec.name).collect();
    let of = |effects: Value| json!({ "length": 0.2, "overrides": { "photo": { "effects": effects } } });
    let looks = names.iter().flat_map(|kind| {
        let timed = json!([{ "id": "fx", "kind": kind, "from": 0.1, "fade_in": 0.0667 }]);
        [of(json!([])), of(json!([{ "id": "fx", "kind": kind }])), of(timed)]
    });
    let p = project(&dir, (W, H), json!([ground([223, 230, 238]), photo]), json!({ "scenes": scenes(&looks.collect::<Vec<_>>()) }));
    let pictures = fine(&p);
    let mut bad = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let frame = |look: usize, n: usize| &pictures[(i * 3 + look) * 6 + n];
        let off = |a: &Picture, wanted: &dyn Fn(usize) -> f64| {
            let all = a.rgb.iter().enumerate().map(|(i, got)| (f64::from(*got) - wanted(i)).abs());
            all.sum::<f64>() / a.rgb.len() as f64
        };
        let half = |at: usize| (f64::from(frame(0, 4).rgb[at]) + f64::from(frame(1, 4).rgb[at])) / 2.0;
        let middle = off(frame(2, 4), &half);
        if frame(2, 2).rgb != frame(0, 2).rgb || frame(2, 5).rgb != frame(1, 5).rgb || middle > 1.0 {
            let [before, after] = [(2, 0), (5, 1)].map(|(n, look)| frame(2, n).rgb == frame(look, n).rgb);
            bad.push(format!("{name}: before {before}, after {after}, {middle:.2} levels off half way"));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

// ---------- Effects on what lies below

/// Three stripes, with an `adjust` between the second and the third.
fn striped(own: Value) -> Value {
    let stripe = |id: &str, x: usize| rect(id, [x, 20, 40, 140], LIGHT, json!({}));
    json!([ground(DARK), stripe("one", 40), stripe("two", 140), own, stripe("above", 240)])
}

const STRIPE: (usize, usize) = (60, 90);
const BESIDE: (usize, usize) = (110, 90);
const ABOVE: (usize, usize) = (260, 90);

#[test]
fn it_changes_what_lies_below_it_in_its_time() {
    let dir = TempDir::new();
    let film = |own: Value| project(&dir, (W, H), striped(own), json!({ "scenes": scenes(&[json!({ "length": 2 })]) }));
    let off = fine(&film(json!({ "id": "empty", "kind": "group" })));
    let p = film(adjust("fx", invert(json!({ "from": 0.6, "to": 1.2, "fade_in": 0.2 })), json!({ "from": 0.2, "to": 1.4 })));
    let with = fine(&p);
    for (frame, stripe, beside) in [
        (17, LIGHT, DARK),
        (21, mean(LIGHT, opposite(LIGHT)), mean(DARK, opposite(DARK))),
        (24, opposite(LIGHT), opposite(DARK)),
        (35, opposite(LIGHT), opposite(DARK)),
        (36, LIGHT, DARK),
    ] {
        seen(&with, frame, STRIPE, stripe, "a stripe below");
        seen(&with, frame, BESIDE, beside, "the ground");
        seen(&with, frame, ABOVE, LIGHT, "what lies above");
    }
    (0..18).chain(36..60).for_each(|n| assert!(with[n].rgb == off[n].rgb, "frame {n} is that of a film without it"));
    same_in_the_editor(&p, &with, &[10, 21, 30, 40]);

    // Its own time works alike.
    let with = fine(&film(adjust("fx", invert(json!({})), json!({ "from": 0.6, "to": 1.2 }))));
    for (frame, wanted) in [(17, DARK), (18, opposite(DARK)), (35, opposite(DARK)), (36, DARK)] {
        seen(&with, frame, BESIDE, wanted, "by the time of the element");
    }
}

#[test]
fn it_stays_inside_of_its_box_its_corners_and_its_mask() {
    let dir = TempDir::new();
    let one = |own: Value| {
        let p = project(&dir, (W, H), striped(own), json!({ "scenes": scenes(&[json!({})]) }));
        let pictures = fine(&p);
        same_in_the_editor(&p, &pictures, &[15]);
        pictures
    };
    let area = json!({ "x": 100, "y": 40, "w": 100, "h": 100 });
    let turned = opposite(DARK);
    let pictures = one(adjust("fx", invert(json!({})), area.clone()));
    seen(&pictures, 5, (102, 42), turned, "in the corner of the box");
    seen(&pictures, 5, (197, 137), turned, "in the other corner");
    seen(&pictures, 5, (97, 90), DARK, "left of the box");
    seen(&pictures, 5, (110, 143), DARK, "below the box");

    let pictures = one(adjust("fx", invert(json!({})), joined(area.clone(), json!({ "radius": 50, "opacity": 0.5 }))));
    seen(&pictures, 5, (102, 42), DARK, "outside of the round corner");
    seen(&pictures, 5, (110, 90), mean(DARK, turned), "half of it");

    let mask = json!({ "shape": "circle", "w": 0.5 });
    let open = json!([{ "id": "go", "tracks": { "mask.x": [[0, 0.25], [0.5, 0.75, "none"]] } }]);
    let pictures = one(adjust("fx", invert(json!({})), json!({ "x": 0, "y": 0, "w": 100, "h": 180, "mask": mask, "motion": open })));
    seen(&pictures, 0, (15, 90), turned, "in the mask");
    seen(&pictures, 0, (85, 100), DARK, "beside it");
    seen(&pictures, 20, (90, 100), turned, "in the mask, which has moved");
    seen(&pictures, 20, (15, 90), DARK, "where it was");

    // A box that moves takes nothing along and leaves nothing behind.
    let go = json!([{ "id": "go", "tracks": { "x": [[0, 0], [1, 180, "none"]] } }]);
    let pictures = one(adjust("fx", invert(json!({})), json!({ "x": 0, "y": 0, "w": 60, "h": 15, "motion": go })));
    for n in 0..30 {
        let left = n * 6;
        for x in (3..W).step_by(9).filter(|x| x.abs_diff(left) > 2 && x.abs_diff(left + 60) > 2) {
            let is_in = x > left && x < left + 60;
            seen(&pictures, n, (x, 7), if is_in { turned } else { DARK }, "a box that moves");
        }
    }
}

#[test]
fn a_blur_knows_what_lies_around_the_box_and_the_film() {
    let dir = TempDir::new();
    let soft = json!({ "id": "soft", "kind": "blur", "amount": 12 });
    // One colour stays that colour up to every edge, in the box and in the film.
    for area in [json!({}), json!({ "x": 100, "y": 60, "w": 80, "h": 60 })] {
        let p = project(&dir, (W, H), json!([ground(LIGHT), adjust("fx", soft.clone(), area)]), json!({ "scenes": scenes(&[json!({})]) }));
        let pictures = fine(&p);
        for (x, y) in [(0, 0), (W - 1, 0), (0, H - 1), (W - 1, H - 1), (W / 2, 0), (100, 60), (179, 119)] {
            seen(&pictures, 3, (x, y), LIGHT, "one colour");
            let got = quick(&p, 0.1).pixel(x, y);
            assert!(got.iter().zip(LIGHT).all(|(a, b)| a.abs_diff(b) <= 8), "in the editor at {x}, {y}: {got:?}");
        }
    }
    // A box beside an edge takes some of the colour behind it.
    let elements = json!([
        ground(DARK),
        rect("half", [160, 0, 160, 180], LIGHT, json!({})),
        adjust("fx", soft, json!({ "x": 0, "y": 0, "w": 156, "h": 180 }))
    ]);
    let pictures = fine(&project(&dir, (W, H), elements, json!({ "scenes": scenes(&[json!({})]) })));
    assert!(pictures[3].pixel(154, 90)[0] > DARK[0] + 60, "{:?}", pictures[3].pixel(154, 90));
    seen(&pictures, 3, (165, 90), LIGHT, "beside the box");
}

#[test]
fn in_a_group_it_changes_only_that_group() {
    let dir = TempDir::new();
    let inner = |id: &str| rect(id, [0, 0, 40, 40], LIGHT, json!({}));
    let group = |children: Value, more: Value| {
        joined(json!({ "id": "group", "kind": "group", "x": 100, "y": 60, "w": 120, "h": 60, "children": children }), more)
    };
    let one = |group: Value| {
        let p = project(&dir, (W, H), json!([ground(DARK), group]), json!({ "scenes": scenes(&[json!({})]) }));
        let pictures = fine(&p);
        same_in_the_editor(&p, &pictures, &[5]);
        pictures
    };
    let (on_it, beside, away) = ((120, 80), (180, 80), (30, 80));
    let turned = [opposite(LIGHT), opposite(DARK)];
    let all = json!({ "x": 0, "y": 0, "w": 120, "h": 60 });
    for (opacity, name) in [(1.0, "a group"), (0.99, "a group that fades a little")] {
        let pictures = one(group(json!([inner("in"), adjust("fx", invert(json!({})), all.clone())]), json!({ "opacity": opacity })));
        seen(&pictures, 5, on_it, turned[0], name);
        seen(&pictures, 5, beside, DARK, name);
        // Alone in there it changes what lies below the group.
        let pictures = one(group(json!([adjust("fx", invert(json!({})), all.clone())]), json!({ "opacity": opacity })));
        seen(&pictures, 5, on_it, turned[1], name);
        seen(&pictures, 5, beside, turned[1], name);
        seen(&pictures, 5, away, DARK, name);
    }
    // In a card with round corners these stay clear, and a group with an effect of its own has nothing below for it.
    let card = joined(
        rect("card", [100, 60, 120, 60], LIGHT, json!({ "radius": 30 })),
        json!({ "children": [adjust("fx", invert(json!({})), all.clone())] }),
    );
    let pictures = one(card);
    seen(&pictures, 5, (160, 90), turned[0], "the card");
    seen(&pictures, 5, (102, 62), DARK, "its corner");
    let glowing = json!({ "effects": [{ "id": "soft", "kind": "blur" }] });
    let pictures = one(group(json!([adjust("fx", invert(json!({})), all.clone())]), glowing));
    seen(&pictures, 5, beside, DARK, "a group with an effect");
    // Two levels down, and with a group around it that turns.
    let deep = json!({ "id": "deep", "kind": "group", "x": 0, "y": 0, "w": 120, "h": 60, "children": [inner("in"), adjust("fx", invert(json!({})), all)] });
    let pictures = one(group(json!([rect("wide", [0, 0, 120, 60], LIGHT, json!({})), deep]), json!({ "rotation": 180 })));
    seen(&pictures, 5, (200, 100), turned[0], "deep in there");
    seen(&pictures, 5, (120, 80), LIGHT, "around the inner group");
}

#[test]
fn one_of_the_film_goes_on_over_cuts_and_transitions() {
    let dir = TempDir::new();
    let other = json!({ "ground": { "fill": hex(LIGHT) } });
    let all = scenes(&[
        json!({}),
        json!({ "overrides": other }),
        json!({ "transition": { "kind": "crossfade", "length": 0.4, "ease": "none" } }),
    ]);
    // Half a second before the first cut until half a second after the second.
    let over = adjust("fx", invert(json!({ "from": 0.5, "to": 2.5, "fade_in": 0.2, "fade_out": 0.2 })), json!({}));
    let p = project(&dir, (W, H), json!([ground(DARK)]), json!({ "scenes": all, "elements": [over] }));
    let pictures = fine(&p);
    let point = (100, 100);
    for (frame, wanted) in [
        (14, DARK),
        (18, mean(DARK, opposite(DARK))),
        (29, opposite(DARK)),
        (30, opposite(LIGHT)),
        (59, opposite(LIGHT)),
        (66, opposite(mean(LIGHT, DARK))),
        (69, opposite(mixed(LIGHT, DARK, 9.0 / 12.0))),
        (72, mean(DARK, opposite(DARK))),
        (75, DARK),
    ] {
        seen(&pictures, frame, point, wanted, "over the cuts");
    }
    same_in_the_editor(&p, &pictures, &[18, 30, 66, 72, 80]);
}

#[test]
fn one_of_a_scene_goes_on_while_the_next_one_comes() {
    let dir = TempDir::new();
    let film = |kind: &str, own: Value| {
        let coming =
            json!({ "transition": { "kind": kind, "length": 0.4, "ease": "none" }, "overrides": { "ground": { "fill": hex(LIGHT) } } });
        let all = scenes(&[json!({ "elements": [of_scene(own)] }), coming]);
        project(&dir, (W, H), json!([ground(DARK)]), json!({ "scenes": all }))
    };
    let turned = opposite(DARK);
    for (own, name) in
        [(json!({}), "without a time"), (json!({ "from": 0.5 }), "with a start"), (json!({ "from": 0.5, "to": 1 }), "until the end")]
    {
        let p = film("crossfade", adjust("fx", invert(json!({ "from": 0.6 })), own));
        let pictures = fine(&p);
        seen(&pictures, 17, (100, 100), DARK, name);
        for (frame, wanted) in [(29, turned), (30, turned), (36, mean(turned, LIGHT)), (45, LIGHT)] {
            seen(&pictures, frame, (100, 100), wanted, name);
        }
        same_in_the_editor(&p, &pictures, &[29, 36, 45]);
    }
    // A shader takes both sides with their effects.
    let pictures = fine(&film("iris", adjust("fx", invert(json!({})), json!({}))));
    seen(&pictures, 31, (3, 3), turned, "in the corner, where the old one still is");
    let is_known = |p: Rgb| [turned, LIGHT].iter().any(|known| p.iter().zip(known).all(|(a, b)| a.abs_diff(*b) <= 6));
    assert!(is_known(pictures[36].pixel(160, 90)), "{:?}", pictures[36].pixel(160, 90));
}

#[test]
fn a_morph_takes_it_along() {
    let dir = TempDir::new();
    let own = |x: usize| of_scene(adjust("fx", invert(json!({})), json!({ "x": x, "y": 0, "w": 80, "h": 180 })));
    let coming = json!({ "transition": { "kind": "morph", "length": 0.4, "ease": "none" }, "elements": [own(200)] });
    let p = project(&dir, (W, H), json!([ground(DARK)]), json!({ "scenes": scenes(&[json!({ "elements": [own(0)] }), coming]) }));
    let pictures = fine(&p);
    for (frame, left) in [(29, 0), (36, 100), (50, 200)] {
        seen(&pictures, frame, (left + 40, 90), opposite(DARK), "in the box");
        seen(&pictures, frame, ((left + 120) % W, 90), DARK, "beside it");
    }
    same_in_the_editor(&p, &pictures, &[29, 36, 50]);
}

#[test]
fn a_clip_below_is_copied_only_where_nothing_changes_it() {
    let dir = TempDir::new();
    record(&dir.join("a.mp4"), 90, None, |n| Picture::textured(W, H).disc((40.0 + 3.0 * n as f64, 90.0), 24.0, RED));
    let screen = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H });
    let scene = json!({ "clips": [{ "id": "c", "slot": "screen", "src": "a.mp4" }] });
    let film = |over: Value| {
        project(
            &dir,
            (W, H),
            json!([screen]),
            json!({ "scenes": scenes(&[scene.clone(), scene.clone(), scene.clone()]), "elements": over }),
        )
    };
    let own = |more: Value| json!([adjust("fx", invert(more), json!({ "from": 1.2, "to": 1.8 }))]);
    let (off, p) = (fine(&film(json!([]))), film(own(json!({}))));
    let output = variant::outputs(&p.script).unwrap().remove(0);
    let compiled = compile::compile(&p, &output).0.unwrap();
    let drawn: Vec<bool> = compiled.clips.iter().map(|job| job.node.is_some()).collect();
    assert_eq!(drawn, [false, true, false], "only the scene with the effect draws its clip");
    let with = fine(&p);
    for n in 0..90 {
        let likeness = if (36..54).contains(&n) {
            let turned = Picture { rgb: off[n].rgb.iter().map(|v| 255 - v).collect(), ..Picture::plain(W, H, DARK) };
            with[n].likeness(&turned)
        } else {
            with[n].likeness(&off[n])
        };
        // Colours are rounded once more where a clip is drawn.
        assert!(likeness > 36.0, "frame {n}: {likeness:.1} dB");
    }
    same_in_the_editor(&p, &with, &[10, 40, 55, 70]);
    // An effect that is off, and an element without any, leave the clip to be copied.
    let compiled = compile::compile(&film(own(json!({ "on": false }))), &output).0.unwrap();
    assert!(compiled.clips.iter().all(|job| job.node.is_none()));
}

/// How the editor limits an effect to one of the clips that follow each other in a slot.
#[test]
fn an_effect_can_change_one_clip_of_a_slot() {
    let dir = TempDir::new();
    record(&dir.join("a.mp4"), 60, None, |_| Picture::plain(W, H, DARK));
    record(&dir.join("b.mp4"), 60, None, |_| Picture::plain(W, H, LIGHT));
    let screen = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H });
    let clips = json!([{ "id": "c1", "slot": "screen", "src": "a.mp4", "out": 0.5 }, { "id": "c2", "slot": "screen", "src": "b.mp4" }]);
    let changed = json!({ "clips": clips, "overrides": { "screen": { "effects": [invert(json!({ "from": 0.5, "fade_out": 0.2 }))] } } });
    let p = project(&dir, (W, H), json!([screen]), json!({ "scenes": scenes(&[json!({ "clips": clips }), changed]) }));
    let pictures = fine(&p);
    let middle = (W / 2, H / 2);
    for (frame, wanted) in [(5, DARK), (20, LIGHT), (35, DARK), (44, DARK), (45, opposite(LIGHT)), (53, opposite(LIGHT))] {
        seen(&pictures, frame, middle, wanted, "one clip of two");
    }
    seen(&pictures, 57, middle, mean(LIGHT, opposite(LIGHT)), "its fade");
    same_in_the_editor(&p, &pictures, &[44, 45, 57]);
}

#[test]
fn captions_above_it_stay_as_they_are() {
    let dir = TempDir::new();
    let pill = |id: &str| json!({ "id": id, "kind": "rect", "w": 60, "h": 24, "fill": hex(LIGHT) });
    let captions = |id: &str, y: usize| json!({ "id": id, "kind": "captions", "x": 130, "y": y, "w": 60, "h": 24, "item": pill(&format!("{id}-pill")) });
    let own = |id: &str| adjust(id, invert(json!({})), json!({}));
    let voice = json!({ "voice": { "text": "One two three four", "lead": 0, "tail": 0 }, "length": 1.5 });
    // Each point with whether it is changed: once by the one of the scene, once by that of the film, or by both.
    let film = |elements: Value, over: Value, camera: Value| {
        project(
            &dir,
            (W, H),
            elements,
            json!({ "scenes": scenes(&[joined(voice.clone(), json!({ "camera": camera }))]), "elements": over }),
        )
    };
    let dot = |id: &str| rect(id, [20, 20, 40, 40], LIGHT, json!({}));
    let look = |p: &Project, wanted: [(Rgb, &str); 3]| {
        let (pictures, found) = export(p);
        assert_eq!(told(&found), [("voice-missing", "script/scenes/s0/voice".to_string(), true)]);
        for ((x, y), (wanted, what)) in [(160, 42), (160, 152), (40, 40)].into_iter().zip(wanted) {
            seen(&pictures, 20, (x, y), wanted, what);
        }
        same_in_the_editor(p, &pictures, &[20]);
    };
    let turned = opposite(LIGHT);
    for camera in [json!([]), json!([{ "at": 0, "box": [0, 0, W, H], "size": 1, "length": 0.1 }])] {
        let elements = json!([ground(DARK), captions("under", 30), dot("dot"), own("fx"), captions("over", 140)]);
        look(&film(elements, json!([]), camera), [(turned, "captions below"), (LIGHT, "captions above"), (turned, "a dot below")]);
    }
    let elements = json!([ground(DARK), captions("under", 30), dot("dot")]);
    let over = json!([own("fx"), captions("over", 140)]);
    look(&film(elements, over, json!([])), [(turned, "captions of the scene"), (LIGHT, "captions of the film"), (turned, "a dot")]);
}

#[test]
fn it_goes_with_the_camera() {
    let dir = TempDir::new();
    let own = adjust("fx", invert(json!({})), json!({ "x": 0, "y": 0, "w": 160, "h": 90 }));
    let camera = json!([{ "at": 0.2, "box": [0, 0, 160, 90], "size": 1, "length": 0.4 }]);
    let elements = json!([ground(DARK), rect("mark", [20, 20, 40, 30], LIGHT, json!({})), own]);
    let script = json!({ "scenes": scenes(&[json!({ "camera": camera })]), "motion_blur": 180 });
    let p = project(&dir, (W, H), elements, script);
    let pictures = fine(&p);
    seen(&pictures, 3, (40, 35), opposite(LIGHT), "the mark");
    seen(&pictures, 3, (200, 120), DARK, "beside the box");
    seen(&pictures, 25, (80, 70), opposite(LIGHT), "the mark from close up");
    seen(&pictures, 25, (310, 170), opposite(DARK), "the box fills the picture");
    same_in_the_editor(&p, &pictures, &[3, 11, 25]);
}

#[test]
fn a_part_of_the_picture_in_the_editor_is_cut_out_of_the_whole() {
    let dir = TempDir::new();
    // The rings of a kaleidoscope lie around the middle of the film, wherever somebody looks.
    let turned = adjust("fx", json!({ "id": "k", "kind": "kaleidoscope" }), json!({}));
    let elements =
        json!([ground(DARK), rect("a", [30, 20, 90, 60], LIGHT, json!({})), rect("b", [200, 90, 60, 70], RED, json!({})), turned]);
    let p = project(&dir, (W, H), elements, json!({ "scenes": scenes(&[json!({})]) }));
    let output = variant::outputs(&p.script).unwrap().remove(0);
    let whole = quick(&p, 0.5);
    let file = dir.join("part.jpg");
    std::fs::write(&file, film::quick(&p, &output, 0.5, 160, Some([80.0, 60.0, 160.0, 90.0]), false).unwrap()).unwrap();
    let part = Picture::read(&file, (160, 90));
    let cut = (60..150).flat_map(|y| (80..240).flat_map(move |x| [(x, y)])).flat_map(|(x, y)| whole.pixel(x, y));
    let likeness = part.likeness(&Picture { w: 160, h: 90, rgb: cut.collect() });
    assert!(likeness > 30.0, "{likeness:.1} dB");
}

// ---------- What the project says about them

#[test]
fn wrong_times_are_found() {
    let dir = TempDir::new();
    let one = |effect: Value| {
        let own = rect("box", [40, 40, 100, 80], LIGHT, json!({ "from": 0.2, "to": 0.6, "effects": [invert(effect)] }));
        told(&check(&project(&dir, (W, H), json!([ground(DARK), own]), json!({ "scenes": scenes(&[json!({})]) }))))
    };
    let at = |more: &str| format!("template/layouts/main/elements/box/effects/turn/{more}");
    assert_eq!(one(json!({ "from": 0.3, "to": 0.5, "fade_in": 0.1 })), []);
    assert_eq!(one(json!({ "from": 0.5, "to": 0.5 })), [("out-of-range", at("to"), false)]);
    assert_eq!(one(json!({ "fade_out": -1 })), [("out-of-range", at("fade_out"), false)]);
    assert_eq!(one(json!({ "from": "soon" }))[0].0, "invalid-value");
    assert_eq!(one(json!({ "form": 1 }))[0].0, "invalid-value");
    let unseen = |found: Vec<(&'static str, String, bool)>| {
        assert_eq!((found.len(), found[0].0, found[0].2), (1, "effect-unseen", true), "{found:?}")
    };
    unseen(one(json!({ "from": 0.7 })));
    unseen(one(json!({ "to": 0.1 })));
    // A scene that was made shorter takes the time away from its effects. The film can still be rendered.
    unseen(one(json!({ "from": 0.7, "to": 0.9, "fade_in": 0.1, "fade_out": 0.1 })));
    unseen(one(json!({ "from": 0.6, "to": 0.9 })));

    let layers = |elements: Value| told(&check(&project(&dir, (W, H), elements, json!({ "scenes": scenes(&[json!({})]) }))));
    unseen(layers(json!([adjust("fx", invert(json!({})), json!({})), ground(DARK)])));
    unseen(layers(json!([ground(DARK), { "id": "fx", "kind": "adjust" }])));
    let film = |own: Value| {
        told(&check(&project(&dir, (W, H), json!([ground(DARK)]), json!({ "scenes": scenes(&[json!({}), json!({})]), "elements": [own] }))))
    };
    assert_eq!(film(adjust("fx", invert(json!({})), json!({}))), []);
    unseen(film(json!({ "id": "fx", "kind": "adjust" })));
    // What makes no sense for it.
    for own in [
        json!({ "shadow": { "dy": 1, "blur": 2, "color": "#000" } }),
        json!({ "look": "warm" }),
        json!({ "motion_blur": 180 }),
        json!({ "motion": [{ "id": "in", "tracks": { "blur": [[0, 8], [1, 0]] } }] }),
    ] {
        let found = layers(json!([ground(DARK), adjust("fx", invert(json!({})), own)]));
        assert!(found.len() == 1 && found[0].0 == "kind-mismatch", "{found:?}");
    }
}

#[test]
fn the_editor_and_agents_are_told_the_times() {
    let dir = TempDir::new();
    let time = |more: Value| joined(json!({ "from": 0.2, "fade_in": 0.1 }), more);
    let own = rect(
        "box",
        [40, 40, 100, 80],
        LIGHT,
        json!({ "effects": [invert(time(json!({ "to": { "main": 0.6 } }))), { "id": "still", "kind": "glow" }, { "id": "off", "kind": "glow", "on": false }] }),
    );
    let over = adjust("fx", invert(json!({ "from": 1.5, "to": 1.9 })), json!({ "from": 1.2 }));
    let p = project(&dir, (W, H), json!([ground(DARK), own]), json!({ "scenes": scenes(&[json!({}), json!({})]), "elements": [over] }));
    write(&p, dir.path());
    let told = app::timeline(dir.path(), None).unwrap();
    let bar = |id: &str, on: bool, timed: bool, from: f64, to: f64, fade_in: f64| json!({ "id": id, "kind": if id == "turn" { "invert" } else { "glow" }, "on": on, "timed": timed, "from": from, "to": to, "fade_in": fade_in, "fade_out": 0.0 });
    let wanted =
        json!([bar("turn", true, true, 1.2, 1.6, 0.1), bar("still", true, false, 1.0, 2.0, 0.0), bar("off", false, false, 1.0, 2.0, 0.0)]);
    assert_eq!(told["scenes"][1]["elements"][1]["effects"], wanted);
    let film = &told["elements"][0];
    assert_eq!((film["kind"].as_str(), &film["from"], &film["to"]), (Some("adjust"), &json!(1.2), &json!(2.0)));
    assert_eq!(film["effects"], json!([bar("turn", true, true, 1.5, 1.9, 0.0)]));

    let there = |id: &str, t: f64| {
        let told = app::boxes(dir.path(), None, t).unwrap();
        told["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap().clone()
    };
    assert_eq!(there("box", 0.0)["effects"], json!([{ "id": "turn", "weight": 0.0 }, { "id": "still", "weight": 1.0 }]));
    // The frame at 0.2667 s is the nearest one.
    assert!((there("box", 0.26)["effects"][0]["weight"].as_f64().unwrap() - 2.0 / 3.0).abs() < 0.01);
    let fx = there("fx", 1.6);
    assert_eq!(
        (&fx["w"], &fx["h"], &fx["seen"], &fx["effects"][0]["weight"]),
        (&json!(W as f64), &json!(H as f64), &json!(true), &json!(1.0))
    );
}

#[test]
fn its_times_are_edited_like_all_values() {
    let dir = TempDir::new();
    let own = rect(
        "box",
        [40, 40, 100, 80],
        LIGHT,
        json!({ "effects": [invert(json!({})), { "id": "glow", "kind": "glow", "from": 0.2 }], "motion": [{ "id": "up", "tracks": { "glow.radius": [[0, 5], [1, 20]] } }] }),
    );
    write(&project(&dir, (W, H), json!([ground(DARK), own]), json!({ "scenes": scenes(&[json!({})]) })), dir.path());
    let at = "template/layouts/main/elements/box/effects/";
    let edit = |ops: Value| {
        let base = app::get(dir.path(), None).unwrap()["revision"].as_str().unwrap().to_string();
        app::edit(dir.path(), &base, ops, Author::Editor)
    };
    let ops = json!([
        { "op": "set", "path": format!("{at}turn/from"), "value": 0.3 }, { "op": "set", "path": format!("{at}turn/fade_in"), "value": { "main": 0.1 } },
        { "op": "rename", "path": format!("{at}glow"), "id": "shine" }, { "op": "set", "path": format!("{at}shine/to"), "value": 0.8 },
        { "op": "insert", "path": "script/elements", "value": adjust("fx", invert(json!({ "from": 0.5 })), json!({})) },
        { "op": "set", "path": "script/elements/fx/effects/turn/to", "value": 0.9 },
    ]);
    assert_eq!(edit(ops).unwrap()["findings"], json!([]));
    let p = Project::open(dir.path()).unwrap();
    let own = &p.template["layouts"]["main"]["elements"][1];
    assert_eq!(
        own["effects"],
        json!([{ "id": "turn", "kind": "invert", "from": 0.3, "fade_in": { "main": 0.1 } }, { "id": "shine", "kind": "glow", "from": 0.2, "to": 0.8 }])
    );
    assert!(own["motion"][0]["tracks"].get("shine.radius").is_some(), "{own:#}");
    assert_eq!(p.script["elements"][0]["effects"][0]["to"], 0.9);
    // One that would end before it starts is refused.
    let told = app::failure(&edit(json!([{ "op": "set", "path": format!("{at}turn/to"), "value": 0.1 }])).unwrap_err());
    assert!(told.to_string().contains("out-of-range"), "{told:#}");
}

#[test]
fn a_film_that_is_made_again_takes_what_has_not_changed() {
    let dir = TempDir::new();
    let film = |to: f64| {
        let over = adjust("fx", invert(json!({})), json!({ "from": 1.2, "to": to }));
        project(&dir, (W, H), json!([ground(DARK)]), json!({ "scenes": scenes(&[json!({}), json!({}), json!({})]), "elements": [over] }))
    };
    let export = |p: &Project| {
        let output = variant::outputs(&p.script).unwrap().remove(0);
        let how = Export { encoder: "lossless".into(), ..Default::default() };
        film::export(p, &output, &dir.join("out.mp4"), &how, &|_| ()).unwrap().0.scenes.iter().map(|scene| scene.cached).collect::<Vec<_>>()
    };
    export(&film(1.8));
    assert_eq!(export(&film(1.6)), [true, false, true]);
}
