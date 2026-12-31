//! Every effect and every transition that the tables list, in a film: the editor's picture, the export and the export in
//! twice the size have to show the same.
mod common;

use std::path::Path;

use agentframes::app;
use agentframes::project::film::Export;
use agentframes::{effects, passage, stencil};
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const W: usize = 320;
const H: usize = 180;
/// Frames of a scene with an effect, of one with a transition, and of the transition into it.
const SHORT: usize = 4;
const FRAMES: usize = 12;
const JOINED: usize = 6;

fn film(dir: &TempDir, scenes: Vec<Value>) {
    let picture = dir.join("photo.png");
    // Soft shapes, hard edges, dark and light, as a photo has them.
    let graph = "gradients=s=400x260:c0=#1d3557:c1=#f1c27d:c2=#e63946:x0=0:y0=0:x1=400:y1=260:nb_colors=3,drawbox=60:50:90:70:white:fill,drawbox=230:120:110:90:#0b132b:fill,drawbox=250:30:60:60:#2a9d8f:fill";
    ffmpeg(&["-f", "lavfi", "-i", graph, "-frames:v", "1", picture.to_str().unwrap()]);
    let script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": W, "h": H }], "scenes": scenes });
    let ground = |fill: &str| json!({ "id": "ground", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": fill });
    let photo = json!({ "id": "photo", "kind": "image", "src": "photo.png", "x": 60, "y": 25, "w": 200, "h": 130 });
    let layouts = json!({
        "photo": { "formats": ["wide"], "elements": [ground("#dfe6ee"), photo] },
        "dark": { "formats": ["wide"], "elements": [ground("#1b1f2a"), { "id": "box", "kind": "rect", "x": 40, "y": 30, "w": 120, "h": 80, "fill": "#f4a261", "radius": 12 }] },
        "masked": { "formats": ["wide"], "elements": [ground("#dfe6ee"), { "id": "group", "kind": "group", "x": 40, "y": 20, "w": 240, "h": 140, "children": [
            { "id": "photo", "kind": "image", "src": "photo.png", "x": 0, "y": 0, "w": 240, "h": 140 },
            { "id": "window", "kind": "ellipse", "x": 40, "y": 20, "w": 150, "h": 100, "fill": "#ff9a50" },
        ] }] },
    });
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), json!({ "tokens": {}, "layouts": layouts }).to_string()).unwrap();
    let told = app::check(dir.path(), None).unwrap();
    assert_eq!(told["errors"], 0, "{told:#}");
}

fn raw(args: &[&str], filter: &str) -> Vec<u8> {
    ffmpeg(&[args, &["-vf", filter, "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"]].concat())
}

/// PSNR in dB.
fn likeness(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let sum: f64 = a.iter().zip(b).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
    10.0 * (65025.0 / (sum / a.len() as f64 + 1e-9)).log10()
}

/// Compares the film at these frames, each with its name.
fn compare(dir: &TempDir, moments: &[(String, usize)]) {
    let render = |scale: usize, folder: &str| {
        let how = Export { encoder: "lossless".into(), scale, ..Export::default() };
        let told = app::render(dir.path(), None, Some(&dir.join(folder)), &how, &|_| ()).unwrap();
        told["films"][0]["file"].as_str().unwrap().to_string()
    };
    let (small, large) = (render(1, "small"), render(2, "large"));
    let mut bad = Vec::new();
    for (name, frame) in moments {
        let at = format!("select=eq(n\\,{frame})");
        let exported = raw(&["-i", &small], &at);
        let doubled = raw(&["-i", &large], &format!("{at},scale={W}:{H}:flags=area"));
        let quick = dir.join("quick.jpg");
        std::fs::write(&quick, app::draft(dir.path(), None, *frame as f64 / 30.0, W, None, false, json!([])).unwrap()).unwrap();
        let quick = raw(&["-i", quick.to_str().unwrap()], "null");
        let [editor, twice] = [likeness(&exported, &quick), likeness(&exported, &doubled)];
        if editor < 27.0 || twice < 24.0 {
            bad.push(format!("{name}: {editor:.1} dB in the editor, {twice:.1} dB in twice the size"));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn every_effect_looks_the_same_everywhere() {
    let dir = TempDir::new();
    let names: Vec<&str> = effects::all().map(|spec| spec.name).collect();
    let scene = |(i, kind): (usize, &&str)| {
        let own = json!({ "photo": { "effects": [{ "id": "fx", "kind": kind }] } });
        json!({ "id": format!("s{i}"), "layout": "photo", "length": SHORT as f64 / 30.0, "overrides": own })
    };
    film(&dir, names.iter().enumerate().map(scene).collect());
    let moments: Vec<(String, usize)> = names.iter().enumerate().map(|(i, name)| (name.to_string(), i * SHORT + 2)).collect();
    compare(&dir, &moments);
}

#[test]
fn every_effect_on_what_lies_below_looks_the_same_everywhere() {
    let dir = TempDir::new();
    let names: Vec<&str> = effects::all().map(|spec| spec.name).collect();
    // On the whole picture, and on a part of it that is half there.
    let looks = names.iter().flat_map(|kind| {
        let part = json!({ "x": 40, "y": 30, "w": 170, "h": 110, "radius": 12 });
        [json!({}), part].into_iter().enumerate().map(move |(i, area)| {
            let mut own =
                json!({ "id": "fx", "kind": "adjust", "effects": [{ "id": "fx", "kind": kind, "fade_in": i as f64 * 4.0 / 30.0 }] });
            own.as_object_mut().unwrap().extend(area.as_object().unwrap().clone());
            (format!("{kind} on {}", ["everything", "a part"][i]), own)
        })
    });
    let looks: Vec<(String, Value)> = looks.collect();
    let scene = |(i, (_, own)): (usize, &(String, Value))| json!({ "id": format!("s{i}"), "layout": "photo", "length": SHORT as f64 / 30.0, "elements": [{ "element": own }] });
    film(&dir, looks.iter().enumerate().map(scene).collect());
    let moments: Vec<(String, usize)> = looks.iter().enumerate().map(|(i, (name, _))| (name.clone(), i * SHORT + 2)).collect();
    compare(&dir, &moments);
}

#[test]
fn every_transition_looks_the_same_everywhere() {
    let dir = TempDir::new();
    let mut scenes = vec![json!({ "id": "first", "layout": "photo", "length": FRAMES as f64 / 30.0 })];
    let mut moments = Vec::new();
    for (i, spec) in passage::PASSAGES.iter().enumerate() {
        let transition = json!({ "kind": spec.name, "length": JOINED as f64 / 30.0 });
        let layout = if i % 2 == 0 { "dark" } else { "photo" };
        scenes.push(json!({ "id": format!("s{i}"), "layout": layout, "length": FRAMES as f64 / 30.0, "transition": transition }));
        moments.push((spec.name.to_string(), (i + 1) * FRAMES + JOINED / 2));
    }
    film(&dir, scenes);
    compare(&dir, &moments);
}

#[test]
fn every_mask_looks_the_same_everywhere() {
    let dir = TempDir::new();
    let mut looks: Vec<(String, Value)> = Vec::new();
    for spec in stencil::SHAPES {
        for (feather, angle, invert) in [(0, 0, false), (24, 20, false), (3, 0, true)] {
            let mut mask =
                json!({ "shape": spec.name, "x": 0.45, "w": 0.6, "h": 0.7, "angle": angle, "feather": feather, "invert": invert });
            if spec.name == "path" {
                mask["d"] = json!("M0 0H100V60H40L10 90V60H0Z");
            }
            looks.push((format!("{} with {feather} px", spec.name), json!({ "photo": { "mask": mask, "rotation": angle / 4 } })));
        }
    }
    let scene = |(i, (_, own)): (usize, &(String, Value))| json!({ "id": format!("s{i}"), "layout": "photo", "length": SHORT as f64 / 30.0, "overrides": own });
    film(&dir, looks.iter().enumerate().map(scene).collect());
    let moments: Vec<(String, usize)> = looks.iter().enumerate().map(|(i, (name, _))| (name.clone(), i * SHORT + 2)).collect();
    compare(&dir, &moments);
}

#[test]
fn an_effect_that_never_changes_is_made_once() {
    let dir = TempDir::new();
    let own = json!({ "photo": { "effects": [{ "id": "soft", "kind": "blur", "amount": 30 }] } });
    film(&dir, vec![json!({ "id": "a", "layout": "photo", "length": 3, "overrides": own })]);
    let how = Export { encoder: "lossless".into(), ..Export::default() };
    let told = app::render(dir.path(), None, None, &how, &|_| ()).unwrap();
    let frames = raw(&["-i", told["films"][0]["file"].as_str().unwrap()], "select=eq(n\\,0)");
    assert_eq!(frames, raw(&["-i", told["films"][0]["file"].as_str().unwrap()], "select=eq(n\\,80)"));
    assert!(Path::new(told["films"][0]["file"].as_str().unwrap()).is_file());
}

#[test]
fn blending_masks_and_motion_blur_look_the_same_everywhere() {
    let dir = TempDir::new();
    let known = app::effects(None);
    let blends: Vec<&str> = known["blends"].as_array().unwrap().iter().map(|blend| blend["name"].as_str().unwrap()).collect();
    assert_eq!(blends.len(), 16);
    let slide = json!([{ "id": "go", "tracks": { "x": [[0, -40], [0.14, 40, "none"]], "rotation": [[0, 0], [0.14, 25, "none"]] } }]);
    let mut looks: Vec<(String, Value)> = blends.iter().map(|blend| (blend.to_string(), json!({ "photo": { "blend": blend } }))).collect();
    looks.push(("motion blur".into(), json!({ "photo": { "motion": slide, "motion_blur": 360 } })));
    looks.push(("motion blur and a blend".into(), json!({ "photo": { "motion": slide, "motion_blur": 180, "blend": "multiply" } })));
    for by in ["alpha", "light"] {
        for invert in [false, true] {
            let mask = json!({ "child": "window", "by": by, "invert": invert });
            looks.push((format!("a mask by {by}, inverted: {invert}"), json!({ "group": { "mask": mask } })));
        }
    }
    let scene = |(i, (_, own)): (usize, &(String, Value))| {
        let layout = if own.get("group").is_some() { "masked" } else { "photo" };
        json!({ "id": format!("s{i}"), "layout": layout, "length": SHORT as f64 / 30.0, "overrides": own })
    };
    film(&dir, looks.iter().enumerate().map(scene).collect());
    let moments: Vec<(String, usize)> = looks.iter().enumerate().map(|(i, (name, _))| (name.clone(), i * SHORT + 2)).collect();
    compare(&dir, &moments);
}
