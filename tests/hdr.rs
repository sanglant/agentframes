//! The export in HDR: what an HDR clip keeps, and that everything else looks as in the usual film.
mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use agentframes::draw::{draw, Assets, Shared};
use agentframes::model::Node;
use agentframes::project::film::Export;
use agentframes::render::{self, RenderOptions};
use agentframes::video::{self, Encoder};
use agentframes::{app, effects, hdr, passage};
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};
use skia_safe::{images, surfaces, AlphaType, ColorType, Data, Image, ImageInfo};

const W: usize = 320;
const H: usize = 64;
/// Colours in HLG: greys up to the brightest, red of P3 at its brightest, and a green that only BT.2020 has.
const PATCHES: [[f64; 3]; 8] = [[0.0; 3], [0.3; 3], [0.5; 3], [0.75; 3], [0.9; 3], [1.0; 3], [0.743, 0.22, 0.02], [0.0, 0.75, 0.0]];

/// Nothing is tested with an ffmpeg that cannot make HDR: an export with it is refused.
fn can() -> bool {
    let can = Encoder::parse("x265").unwrap().works();
    assert!(can || std::env::var_os("CI").is_none(), "the tests on GitHub have an ffmpeg with libx265");
    can
}

fn yuv([r, g, b]: [f64; 3]) -> [f64; 3] {
    let y = 0.2627 * r + 0.678 * g + 0.0593 * b;
    [64.0 + 876.0 * y, 512.0 + 896.0 * (b - y) / 1.8814, 512.0 + 896.0 * (r - y) / 1.4746]
}

/// The formula once more, exactly.
fn hlg(hex: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = hex.map(|v| (v / 255.0).powf(2.4) * 0.203);
    let light = [
        0.627404 * r + 0.329283 * g + 0.043313 * b,
        0.069097 * r + 0.919541 * g + 0.011362 * b,
        0.016391 * r + 0.088013 * g + 0.895596 * b,
    ];
    let y = (0.2627 * light[0] + 0.678 * light[1] + 0.0593 * light[2]).max(1e-12);
    light.map(|v| {
        let v = v * y.powf(-1.0 / 6.0);
        if v <= 1.0 / 12.0 {
            (3.0 * v).sqrt()
        } else {
            0.17883277 * (12.0 * v - 0.28466892).ln() + 0.55991073
        }
    })
}

/// A second of the patches beside each other.
fn clip(dir: &TempDir, name: &str) {
    let raw: Vec<u8> =
        (0..3).flat_map(|c| (0..W * H).map(move |i| yuv(PATCHES[i % W / (W / 8)])[c].round() as u16)).flat_map(u16::to_le_bytes).collect();
    written(dir, name, &raw.repeat(30), video::Matrix::Hlg);
}

/// Frames in 4:4:4 of 10 bits as a file like that of a phone.
fn written(dir: &TempDir, name: &str, frames: &[u8], matrix: video::Matrix) {
    std::fs::write(dir.join("raw"), frames).unwrap();
    let (raw, out) = (dir.join("raw"), dir.join(name));
    let places = video::middle("out", "yuv420p10le");
    let filter = format!("scale=flags=bicubic{places},format=yuv420p10le");
    let size = format!("{W}x{H}");
    let mut args = vec!["-f", "rawvideo", "-pix_fmt", "yuv444p10le", "-s", &size, "-r", "30"];
    // Newer versions write only what the input has said already.
    args.extend(video::tags(matrix));
    args.extend(["-i", raw.to_str().unwrap(), "-vf", &filter]);
    args.extend(["-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error:qp=2", "-tag:v", "hvc1"]);
    args.extend(video::tags(matrix));
    ffmpeg(&[&args[..], &[out.to_str().unwrap()]].concat());
}

fn film(dir: &TempDir, elements: Value, clips: Value) {
    let script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": W, "h": H }],
        "scenes": [{ "id": "a", "layout": "main", "length": 0.3, "clips": clips }] });
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": elements } } });
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();
}

fn export(dir: &TempDir) -> Value {
    app::render(dir.path(), None, None, &Export { encoder: "x265-lossless".into(), ..Export::default() }, &|_| ()).unwrap()
}

/// The mean of a box in the last frame: light and both colours in 10 bits.
fn mean(file: &Path, [x, y, w, h]: [usize; 4]) -> [f64; 3] {
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "yuv420p10le", "-"]);
    let size = W * H * 3;
    let last = &raw[raw.len() - size..];
    let plane = |from: usize, wide: usize, [x, y, w, h]: [usize; 4]| {
        let of = |x: usize, y: usize| f64::from(u16::from_le_bytes([last[from + (y * wide + x) * 2], last[from + (y * wide + x) * 2 + 1]]));
        (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))).map(|(x, y)| of(x, y)).sum::<f64>() / (w * h) as f64
    };
    let half = [x / 2, y / 2, w / 2, h / 2];
    [plane(0, W, [x, y, w, h]), plane(W * H * 2, W / 2, half), plane(W * H * 5 / 2, W / 2, half)]
}

#[track_caller]
fn near(got: [f64; 3], want: [f64; 3], within: f64, what: &str) {
    assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() <= within), "{what}: {got:.1?}, not {want:.1?}");
}

#[test]
fn an_hdr_clip_keeps_its_light_however_it_is_shown() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    clip(&dir, "sun.mp4");
    let element = json!({ "id": "s", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H });
    let with = |more: Value| {
        let mut all = element.clone();
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    };
    let own = json!({ "id": "c", "slot": "s", "src": "sun.mp4" });
    let slow = json!({ "id": "c", "slot": "s", "src": "sun.mp4", "speed": { "rate": 0.5, "frames": "sharp" }, "out": 0.5 });
    let blurred = json!([{ "id": "b", "kind": "blur", "amount": 1 }]);
    for (what, element, clip) in [
        ("as it is", element.clone(), &own),
        ("slowed down", element.clone(), &slow),
        ("with an effect", with(json!({ "effects": blurred })), &own),
    ] {
        film(&dir, json!([element]), json!([clip]));
        let told = export(&dir);
        assert_eq!(told["findings"], json!([]), "{what}");
        let file = PathBuf::from(told["films"][0]["file"].as_str().unwrap());
        assert!(file.ends_with("en-wide-hdr.mp4"), "{file:?}");
        for (i, patch) in PATCHES.into_iter().enumerate() {
            near(mean(&file, [i * 40 + 12, 24, 16, 16]), yuv(patch), 2.5, &format!("{what}, patch {i}"));
        }
    }
    let tells = |what: &str| {
        let file = dir.join("out/en-wide-hdr.mp4");
        let told = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v", "-show_entries", &format!("stream={what}"), "-of", "csv=p=0"])
            .arg(file)
            .output();
        String::from_utf8(told.unwrap().stdout).unwrap().trim().to_string()
    };
    assert_eq!(tells("codec_tag_string,pix_fmt"), "hvc1,yuv420p10le");
    assert_eq!(tells("color_space,color_transfer,color_primaries"), "bt2020nc,arib-std-b67,bt2020");
}

#[test]
fn graphics_are_as_bright_as_in_the_usual_film_also_over_light() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    clip(&dir, "sun.mp4");
    let colours = [[255.0; 3], [0.0, 0.0, 255.0], [47.0, 107.0, 255.0], [128.0; 3]];
    let mut elements = vec![json!({ "id": "s", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H })];
    for (i, c) in colours.iter().enumerate() {
        let fill = format!("#{:02x}{:02x}{:02x}", c[0] as u8, c[1] as u8, c[2] as u8);
        elements.push(json!({ "id": format!("r{i}"), "kind": "rect", "x": 160 + i * 20, "y": 0, "w": 20, "h": 32, "fill": fill }));
    }
    elements.push(json!({ "id": "veil", "kind": "rect", "x": 200, "y": 32, "w": 40, "h": 32, "fill": "#00000080" }));
    film(&dir, json!(elements), json!([{ "id": "c", "slot": "s", "src": "sun.mp4" }]));
    let file = PathBuf::from(export(&dir)["films"][0]["file"].as_str().unwrap());
    for (i, colour) in colours.into_iter().enumerate() {
        near(mean(&file, [164 + i * 20, 8, 12, 16]), yuv(hlg(colour)), 1.5, &format!("colour {i}"));
    }
    // Half of black over the brightest light: as over white in the usual film, and half of what is above.
    let veiled = hlg([127.0; 3])[0] + 0.25 * 127.0 / 255.0;
    near(mean(&file, [212, 40, 16, 16]), yuv([veiled; 3]), 4.0, "the veil");
}

#[test]
fn what_changes_is_painted_as_if_all_of_it_was() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    clip(&dir, "sun.mp4");
    film(
        &dir,
        json!([{ "id": "s", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H }]),
        json!([{ "id": "c", "slot": "s", "src": "sun.mp4", "speed": { "rate": 0.5, "frames": "sharp" }, "out": 0.5 }]),
    );
    export(&dir);
    let clips = dir.join(".agentframes/cache/clips");
    let copy =
        std::fs::read_dir(&clips).unwrap().flatten().map(|entry| entry.path()).find(|file| file.extension().is_some_and(|e| e == "mp4"));
    std::fs::copy(copy.unwrap(), dir.join("copy.mp4")).unwrap();
    let moves = |from: f64, to: f64, prop: &str| json!([{ "prop": prop, "from": from, "to": to, "at": 0, "dur": 0.4, "ease": "none" }]);
    let scene = json!({ "id": "a", "first": 0, "frames": 9, "phase": 0, "under": [
        { "kind": "rect", "fill": "#203040", "x": 0, "y": 0, "w": W, "h": H },
        { "kind": "video", "src": "copy.mp4", "at": 0.1, "seconds": 0.15, "size": [W, H], "matrix": "hlg", "x": 0, "y": 0, "w": 160, "h": 32, "tweens": moves(0.0, 90.0, "x") },
    ], "over": [
        { "kind": "cover", "amount": 5, "radius": 4, "x": 120, "y": 8, "w": 50, "h": 30 },
        { "kind": "rect", "fill": "#ffffff", "x": 20, "y": 10, "w": 80, "h": 12, "tweens": moves(0.0, 1.0, "opacity") },
        { "kind": "rect", "fill": "#808080", "blend": "multiply", "x": 200, "y": 0, "w": 50, "h": 50 },
    ] });
    let film = serde_json::from_value(json!({ "width": W, "height": H, "fps": 30, "fonts": {}, "audio": [], "scenes": [scene] })).unwrap();
    let drawn = [1, 100].map(|chunk| {
        let out = dir.join(&format!("{chunk}.mp4"));
        let how =
            RenderOptions { encoder: "x265-lossless".into(), scale: 1, jobs: Some(2), threads: Some(1), chunk: Some(chunk), cache: None };
        let report = render::render(&film, dir.path(), &out, &how).unwrap();
        (report.scenes[0].repainted, ffmpeg(&["-i", out.to_str().unwrap(), "-map", "0:v", "-f", "md5", "-"]))
    });
    assert!(drawn[1].0 < 90.0, "{}", drawn[1].0);
    assert_eq!(drawn[0].1, drawn[1].1);
}

fn painted(assets: &Assets, node: &Node, is_light: bool) -> Vec<u8> {
    let info = ImageInfo::new((96, 64), ColorType::BGRA8888, AlphaType::Premul, None);
    let mut pixels = vec![0; 96 * 64 * 4];
    let mut surface = surfaces::wrap_pixels(&info, &mut pixels, 96 * 4, None).unwrap();
    assets.light.set(is_light);
    draw(surface.canvas(), assets, node, 0.9);
    assets.light.set(false);
    drop(surface);
    pixels
}

/// Holds for every effect and every transition that is ever added: where a clip has no light, none appears, and the light has the shape
/// of the picture.
#[test]
fn nothing_makes_light_by_itself() {
    let image = |color: &dyn Fn(usize, usize) -> [u8; 4]| -> Image {
        let bytes: Vec<u8> = (0..96 * 64).flat_map(|i| color(i % 96, i / 96)).collect();
        let info = ImageInfo::new((96, 64), ColorType::BGRA8888, AlphaType::Premul, None);
        images::raster_from_data(&info, Data::new_copy(&bytes), 96 * 4).unwrap()
    };
    let shared = Shared::default();
    let assets = Assets::new(Path::new("."), &BTreeMap::new(), 30.0, &shared).unwrap();
    assets.reels.borrow_mut().insert("v 0@0".into(), image(&|x, y| [(x * 2) as u8, (y * 4) as u8, if x > 48 { 255 } else { 20 }, 255]));
    assets.rests.borrow_mut().insert("v 0@0".into(), image(&|_, _| [hdr::NONE, hdr::NONE, hdr::NONE, 255]));
    let video = json!({ "kind": "video", "src": "v", "at": 0, "seconds": 9, "size": [96, 64], "x": 0, "y": 0, "w": 96, "h": 64, "origin": [48, 32], "base": { "scale": 0.8 } });
    let ground = json!({ "kind": "rect", "fill": "#3366aa", "x": 0, "y": 0, "w": 96, "h": 64 });
    let mut nodes: Vec<(String, Value)> = Vec::new();
    for spec in effects::all() {
        let mut node = video.clone();
        node["effects"] = json!([{ "kind": spec.name }]);
        nodes.push((spec.name.into(), node));
    }
    for spec in passage::PASSAGES {
        for share in [0.2, 0.5, 0.8] {
            let node = json!({ "kind": "passage", "how": { "kind": spec.name }, "before": [video], "after": [ground], "x": 0, "y": 0, "w": 96, "h": 64, "base": { "drawn": share } });
            nodes.push((format!("{} at {share}", spec.name), node));
        }
    }
    for (name, node) in nodes {
        let node: Node = serde_json::from_value(node).unwrap();
        let (picture, light) = (painted(&assets, &node, false), painted(&assets, &node, true));
        for (own, light) in picture.chunks_exact(4).zip(light.chunks_exact(4)) {
            let none = (f64::from(light[3]) * f64::from(hdr::NONE) / 255.0).round() as u8;
            assert!(
                own[3].abs_diff(light[3]) <= 2 && light[..3].iter().all(|v| v.abs_diff(none) <= 2),
                "{name}: {own:?} has the light {light:?}"
            );
        }
    }
}

#[test]
fn what_hdr_cannot_do_is_told() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    film(&dir, json!([{ "id": "r", "kind": "rect", "x": 0, "y": 0, "w": W, "h": H, "fill": "#ffffff" }]), json!([]));
    assert_eq!(export(&dir)["findings"][0]["code"], "hdr-idle");
    assert!(Export::encoder(Some("x264"), true).is_err());
    assert_eq!(Export::encoder(None, true).unwrap(), "x265");
}

/// A clip with these values beside each other for a second, and a bright disc from its second fifth on.
fn sun(dir: &TempDir, name: &str, transfer: video::Matrix) {
    let of = |i: usize, n: usize| {
        let (x, y) = ((i % W) as i32, (i / W) as i32);
        if n >= 6 && (x - 160).pow(2) + (y - 32).pow(2) < 24 * 24 {
            [0.9, 0.87, 0.8]
        } else {
            [0.35 + 0.01 * f64::from((x / 4 + y / 4) % 2); 3]
        }
    };
    let raw: Vec<u8> = (0..30)
        .flat_map(|n| (0..3).flat_map(move |c| (0..W * H).map(move |i| yuv(of(i, n))[c].round() as u16)))
        .flat_map(u16::to_le_bytes)
        .collect();
    written(dir, name, &raw, transfer);
}

fn disc(file: &Path) -> f64 {
    mean(file, [152, 24, 16, 16])[0]
}

fn exported(dir: &TempDir) -> (PathBuf, Value) {
    let told = export(dir);
    (PathBuf::from(told["films"][0]["file"].as_str().unwrap()), told)
}

#[test]
fn what_is_cut_out_keeps_its_light() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    sun(&dir, "sun.mp4", video::Matrix::Hlg);
    let video = json!({ "id": "v", "kind": "video", "src": "sun.mp4", "x": 0, "y": 0, "w": W, "h": H });
    film(&dir, json!([video]), json!([]));
    let plain = disc(&exported(&dir).0);
    let mut cut = video.clone();
    (cut["id"], cut["cutout"]) = (json!("p"), json!({ "on": { "since": 0 } }));
    let between = json!({ "id": "r", "kind": "rect", "x": 100, "y": 24, "w": 120, "h": 16, "fill": "#ff3366" });
    film(&dir, json!([video, between, cut]), json!([]));
    let (file, told) = exported(&dir);
    assert_eq!(told["findings"], json!([]), "{told:#}");
    let own = disc(&file);
    assert!(plain > 780.0 && (plain - own).abs() < 8.0, "{own} instead of {plain}");
}

#[test]
fn pq_looks_and_turned_clips() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    // 203 nits are 58% of PQ, and 1000 nits 75%.
    let raw: Vec<u8> = (0..3)
        .flat_map(|c| (0..W * H).map(move |i| yuv([[0.58; 3], [0.7518; 3]][i % W / (W / 2)])[c].round() as u16))
        .flat_map(u16::to_le_bytes)
        .collect();
    written(&dir, "pq.mp4", &raw.repeat(30), video::Matrix::Pq);
    let element = json!([{ "id": "s", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H }]);
    film(&dir, element.clone(), json!([{ "id": "c", "slot": "s", "src": "pq.mp4" }]));
    let file = exported(&dir).0;
    for (x, code) in [(72, 0.75), (232, 1.0)] {
        near(mean(&file, [x, 24, 16, 16]), yuv([code; 3]), 4.0, "PQ");
    }

    // A look changes the picture, and the light stays on it.
    clip(&dir, "sun.mp4");
    film(&dir, element.clone(), json!([{ "id": "c", "slot": "s", "src": "sun.mp4", "look": { "saturation": 0 } }]));
    let file = exported(&dir).0;
    let [grey, u, v] = mean(&file, [2 * 40 + 12, 24, 16, 16]);
    assert!((grey - yuv([0.5; 3])[0]).abs() < 4.0 && (u - 512.0).abs() < 4.0 && (v - 512.0).abs() < 4.0, "{grey} {u} {v}");
    assert!(mean(&file, [5 * 40 + 12, 24, 16, 16])[0] > 930.0);

    // As a phone that is held upright writes it.
    let (from, to) = (dir.join("sun.mp4"), dir.join("up.mp4"));
    ffmpeg(&["-display_rotation", "180", "-i", from.to_str().unwrap(), "-c", "copy", "-tag:v", "hvc1", to.to_str().unwrap()]);
    film(&dir, element, json!([{ "id": "c", "slot": "s", "src": "up.mp4" }]));
    near(mean(&exported(&dir).0, [2 * 40 + 12, 24, 16, 16]), yuv(PATCHES[5]), 3.0, "turned");
}

#[test]
fn everybody_can_export_it() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    clip(&dir, "sun.mp4");
    let element = json!([{ "id": "s", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H }]);
    film(&dir, element, json!([{ "id": "c", "slot": "s", "src": "sun.mp4" }]));
    assert_eq!(app::get(dir.path(), None).unwrap()["outputs"][0]["hdr"], true);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_agentframes"))
        .args(["render", dir.path().to_str().unwrap(), "--hdr", "--surround", "--json"])
        .output()
        .unwrap();
    let told: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(told["films"][0]["file"].as_str().unwrap().ends_with("en-wide-hdr.mp4"), "{told:#}");
    // The usual film lies beside it and is another one.
    app::render(dir.path(), None, None, &Export::default(), &|_| ()).unwrap();
    assert!(dir.join("out/en-wide.mp4").is_file() && dir.join("out/en-wide-hdr.mp4").is_file());
}

#[test]
fn a_clip_that_does_not_say_what_it_is() {
    if !can() {
        return;
    }
    let dir = TempDir::new();
    clip(&dir, "sun.mp4");
    let element = json!([{ "id": "s", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H }]);
    let (from, to) = (dir.join("sun.mp4"), dir.join("dull.mp4"));
    let forget = "hevc_metadata=transfer_characteristics=2";
    let more = ["-color_trc", "unknown"];
    ffmpeg(&[&["-i", from.to_str().unwrap(), "-c", "copy", "-bsf:v", forget][..], &more, &[to.to_str().unwrap()]].concat());
    film(&dir, element, json!([{ "id": "c", "slot": "s", "src": "dull.mp4" }]));
    let told = export(&dir);
    let codes: Vec<&str> = told["findings"].as_array().unwrap().iter().filter_map(|found| found["code"].as_str()).collect();
    assert!(codes.contains(&"hdr-unclear") && codes.contains(&"hdr-idle"), "{told:#}");
    for code in ["hdr-idle", "hdr-held", "hdr-unclear"] {
        assert!(app::guide().contains(&format!("| `{code}` |")), "{code} is not in the guide");
    }
}
