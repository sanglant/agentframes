mod common;

use std::path::Path;

use agentframes::model::{Ease, Film};
use agentframes::render::{self, RenderOptions};
use common::{ffmpeg, film, pixel, TempDir};
use serde_json::{json, Value};

fn movie(fonts: Value, nodes: Value) -> String {
    let scene = json!({"id": "a", "first": 0, "frames": 1, "phase": 0.0, "under": [], "over": nodes});
    json!({"width": 320, "height": 180, "fps": 30, "fonts": fonts, "scenes": [scene], "audio": []}).to_string()
}

fn jost() -> Value {
    json!({"jost": "Jost.ttf"})
}

/// The first frame of a film with these nodes, as a PNG.
fn shot(nodes: Value) -> (TempDir, std::path::PathBuf) {
    let (film, dir) = film(&movie(jost(), nodes));
    let png = dir.join("out.png");
    render::still(&film, dir.path(), 0.0, &png).unwrap();
    (dir, png)
}

fn gradient(angle: f32, from: &str, to: &str) -> Value {
    json!({"linear": {"angle": angle, "stops": [[0.0, from], [1.0, to]]}})
}

fn near(got: [u8; 3], want: [u8; 3]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 8)
}

#[test]
fn linear_fill() {
    let (_dir, png) = shot(json!([{"kind": "rect", "w": 100, "h": 100, "fill": gradient(180.0, "#000000", "#ffffff")}]));
    let [top, bottom] = [pixel(&png, 50, 10), pixel(&png, 50, 90)];
    assert!(top.iter().all(|&v| v < 40), "{top:?}");
    assert!(bottom.iter().all(|&v| v > 215), "{bottom:?}");
}

#[test]
fn path_gradient_spans_the_node_box() {
    let path = json!({"kind": "path", "d": "M0 0H200V100H0Z", "x": 100, "y": 40, "w": 200, "h": 100, "fill": gradient(90.0, "#000000", "#ffffff")});
    let (_dir, png) = shot(json!([path]));
    let [left, middle, right] = [pixel(&png, 110, 90), pixel(&png, 200, 90), pixel(&png, 290, 90)];
    assert!(left[0] < 30 && right[0] > 225 && middle[0].abs_diff(128) < 10, "{left:?} {middle:?} {right:?}");
}

#[test]
fn gradient_text() {
    let span = json!({"text": "I", "color": gradient(180.0, "#ff0000", "#0000ff")});
    let (_dir, png) = shot(json!([{"kind": "text", "font": "jost", "size": 150, "x": 20, "y": 10, "w": 100, "h": 160, "spans": [span]}]));
    let rgb = ffmpeg(&["-i", png.to_str().unwrap(), "-pix_fmt", "rgb24", "-f", "rawvideo", "-"]);
    let ink = |p: &[u8]| p[0] as u32 + p[2] as u32;
    let rows = rgb.chunks(320 * 3).map(|row| row.chunks(3).max_by_key(|p| ink(p)).unwrap());
    let inked: Vec<(usize, &[u8])> = rows.enumerate().filter(|(_, p)| ink(p) > 180).collect();
    let (first, last) = (inked[3], inked[inked.len() - 4]);
    assert!(first.1[0] > 180 && first.1[2] < 80 && last.1[2] > 180 && last.1[0] < 80, "{first:?} {last:?}");
    // The gradient runs over the node's box, from y 10 to 170, not over the glyph.
    for (y, p) in [first, last] {
        let blue = 255.0 * (y as f32 + 0.5 - 10.0) / 160.0;
        assert!((p[2] as f32 - blue).abs() < 10.0, "row {y}: blue {}, wanted {blue}", p[2]);
    }
}

/// The letters come from the fonts of the system, which are looked for only where a drawing has text.
#[test]
fn text_in_an_svg() {
    let dark = |inside: &str| {
        let (film, dir) = film(&movie(
            json!({}),
            json!([
                {"kind": "rect", "w": 320, "h": 180, "fill": "#ffffff"},
                {"kind": "svg", "w": 320, "h": 180, "src": "word.svg"}
            ]),
        ));
        let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='320' height='180'><rect width='20' height='20'/>{inside}</svg>");
        std::fs::write(dir.join("word.svg"), svg).unwrap();
        let png = dir.join("out.png");
        render::still(&film, dir.path(), 0.0, &png).unwrap();
        let grey = ffmpeg(&["-i", png.to_str().unwrap(), "-pix_fmt", "gray", "-f", "rawvideo", "-"]);
        grey.iter().filter(|light| **light < 100).count()
    };
    let (without, with) = (dark(""), dark("<text x='30' y='120' font-size='80'>Word</text>"));
    assert!(without.abs_diff(400) < 30 && with > without + 800, "{without} dark pixels without letters, {with} with them");
}

#[test]
fn stroke_inside() {
    let stroke = json!({"width": 4, "color": "#ff0000"});
    let (_dir, png) = shot(json!([
        {"kind": "rect", "w": 320, "h": 180, "fill": "#00ff00"},
        {"kind": "rect", "x": 20, "y": 20, "w": 200, "h": 100, "fill": "#0000ff", "stroke": stroke}
    ]));
    for (x, y, want) in [(22, 70, [255, 0, 0]), (26, 70, [0, 0, 255]), (19, 70, [0, 255, 0]), (120, 22, [255, 0, 0])] {
        let got = pixel(&png, x, y);
        assert!(near(got, want), "({x}, {y}): {got:?}, wanted {want:?}");
    }
}

#[test]
fn stroke_of_half_the_box_fills_it() {
    let stroke = json!({"width": 20, "color": "#ff0000"});
    let (_dir, png) = shot(json!([{"kind": "rect", "w": 100, "h": 40, "radius": 8, "fill": "#0000ff", "stroke": stroke}]));
    let got = pixel(&png, 50, 20);
    assert!(near(got, [255, 0, 0]), "{got:?}");
}

#[test]
fn stroke_follows_the_corners() {
    let stroke = json!({"width": 8, "color": "#ff0000"});
    let (_dir, png) = shot(json!([{"kind": "rect", "w": 100, "h": 100, "radius": 40, "fill": "#0000ff", "stroke": stroke}]));
    // On the diagonal the outer edge is at 11.7 and the inner one at 17.4.
    let [outside, rim, inside] = [pixel(&png, 6, 6), pixel(&png, 14, 14), pixel(&png, 22, 22)];
    assert!(near(outside, [0, 0, 0]) && near(rim, [255, 0, 0]) && near(inside, [0, 0, 255]), "{outside:?} {rim:?} {inside:?}");
}

fn widths(fonts: Value) -> Vec<f32> {
    let (_, dir) = film(&movie(jost(), json!([])));
    std::fs::write(dir.join("fonts.json"), json!({"fonts": fonts}).to_string()).unwrap();
    let item = |font: &str| json!({"font": font, "size": 100, "text": "Rankings everywhere"});
    render::measure(&dir.join("fonts.json"), &json!([item("a"), item("b")]).to_string()).unwrap()
}

#[test]
fn weights_differ() {
    let w = widths(json!({"a": {"src": "Jost.ttf", "wght": 400}, "b": {"src": "Jost.ttf", "wght": 700}}));
    assert!((w[1] - w[0]).abs() > 0.02 * w[0], "{w:?}");
}

fn ease(name: &str) -> Ease {
    serde_json::from_value(json!(name)).unwrap()
}

#[test]
fn ease_values() {
    for (name, p, want) in [
        ("sineInOut", 0.25, 0.146447),
        ("backOut(1.8)", 0.5, 1.1),
        ("backIn(1.8)", 0.5, -0.1),
        ("power1In", 0.5, 0.25),
        ("power1InOut", 0.25, 0.125),
        ("power1InOut", 0.75, 0.875),
        ("power3InOut", 0.25, 0.03125),
        ("power3InOut", 0.75, 0.96875),
        ("expoIn", 0.5, 0.0234375),
        ("sineIn", 0.5, 0.292893),
        ("sineOut", 0.5, std::f32::consts::FRAC_1_SQRT_2),
    ] {
        let got = ease(name).apply(p);
        assert!((got - want).abs() < 1e-4, "{name}({p}) = {got}, wanted {want}");
    }
    for i in 0..=20 {
        let p = i as f32 / 20.0;
        assert_eq!(ease("back2Out").apply(p), ease("backOut(2)").apply(p), "at {p}");
    }
}

#[test]
fn old_eases_parse() {
    let old = ["none", "power1Out", "power2In", "power2Out", "power2InOut", "power3In", "power3Out", "expoOut", "back2Out"];
    let new = ["power1In", "power1InOut", "power3InOut", "expoIn", "sineIn", "sineOut", "sineInOut", "backIn(1.7)", "backOut(2)"];
    for name in old.into_iter().chain(new) {
        assert_eq!(serde_json::to_string(&ease(name)).unwrap(), format!("\"{name}\""));
    }
}

#[test]
fn unknown_ease() {
    for name in ["bounce", "backOut", "backOut()", "backOut(x)", "backIn(inf)", "backIn(-1)", "backOut(1e30)"] {
        let error = serde_json::from_value::<Ease>(json!(name)).err().unwrap_or_else(|| panic!("{name} was read")).to_string();
        for known in [name, "none", "power3InOut", "sineInOut", "back2Out", "backIn(n)", "backOut(n)"] {
            assert!(error.contains(known), "{known:?} is not in: {error}");
        }
    }
}

fn problems(film: &Film, dir: &Path) -> String {
    render::validate(film, dir).join("\n")
}

fn refused(fonts: Value, node: Value, expected: &str) {
    let (film, dir) = film(&movie(fonts, json!([node])));
    let all = problems(&film, dir.path());
    assert!(all.contains(expected), "{node}: missing {expected:?} in:\n{all}");
}

#[test]
fn bad_gradient_refused() {
    let rect = |stops: Value| json!({"kind": "rect", "w": 10, "h": 10, "fill": {"linear": {"angle": 180, "stops": stops}}});
    refused(jost(), rect(json!([[0, "#000"]])), "two stops");
    refused(jost(), rect(json!([])), "two stops");
    refused(jost(), rect(json!([[0, "#000"], [1, "blue"]])), "\"blue\"");
    for stops in [json!([[0.6, "#000"], [0.4, "#fff"]]), json!([[-0.1, "#000"], [1, "#fff"]]), json!([[0, "#000"], [1.5, "#fff"]])] {
        refused(jost(), rect(stops), "in order");
    }
    let endless = json!({"linear": {"angle": 1e39, "stops": [[0, "#000"], [1, "#fff"]]}});
    refused(jost(), json!({"kind": "rect", "w": 10, "h": 10, "fill": endless}), "angle");
    let one = json!({"linear": {"angle": 0, "stops": [[0, "#000"]]}});
    refused(jost(), json!({"kind": "path", "d": "M0 0H9V9Z", "w": 9, "h": 9, "fill": one}), "two stops");
    refused(
        jost(),
        json!({"kind": "text", "font": "jost", "size": 20, "w": 10, "h": 20, "spans": [{"text": "x", "color": one}]}),
        "two stops",
    );
}

#[test]
fn bad_stroke_refused() {
    let rect =
        |width: f32, color: &str| json!({"kind": "rect", "w": 100, "h": 20, "fill": "#000", "stroke": {"width": width, "color": color}});
    for width in [-1.0, 10.5, 1e30] {
        refused(jost(), rect(width, "#fff"), "stroke width");
    }
    refused(jost(), rect(1.0, "white"), "\"white\"");
    let (film, dir) = film(&movie(jost(), json!([rect(10.0, "#fff"), rect(0.0, "#fff")])));
    assert_eq!(problems(&film, dir.path()), "");
}

/// The fixture font without its table of variation axes.
fn make_static(dir: &TempDir) {
    let mut bytes = std::fs::read(dir.join("Jost.ttf")).unwrap();
    let tag = bytes.windows(4).position(|w| w == b"fvar").unwrap();
    bytes[tag..tag + 4].copy_from_slice(b"zvar");
    std::fs::write(dir.join("static.ttf"), bytes).unwrap();
}

#[test]
fn bad_weight_refused() {
    for wght in [99, 901] {
        refused(json!({"jost": {"src": "Jost.ttf", "wght": wght}}), json!({"kind": "group", "children": []}), "100 to 900");
    }
    let (film, dir) = film(&movie(json!({"a": {"src": "static.ttf", "wght": 400}, "b": "static.ttf"}), json!([])));
    make_static(&dir);
    let all = problems(&film, dir.path());
    assert!(all.contains("no weight axis") && all.lines().count() == 1, "{all}");
}

#[test]
fn another_weight_is_drawn_anew() {
    let text = json!({"kind": "text", "font": "jost", "size": 40, "w": 200, "h": 50, "spans": [{"text": "weight", "color": "#fff"}]});
    let (mut heavy, _) = film(&movie(json!({"jost": {"src": "Jost.ttf", "wght": 700}}), json!([text])));
    let (light, dir) = film(&movie(json!({"jost": {"src": "Jost.ttf", "wght": 400}}), json!([text])));
    let o = RenderOptions { encoder: "x264".into(), scale: 1, jobs: None, threads: None, chunk: None, cache: Some(dir.join("cache")) };
    let cached = |film: &Film| render::render(film, dir.path(), &dir.join("out.mp4"), &o).unwrap().scenes[0].cached;
    assert!(!cached(&light));
    assert!(cached(&light));
    heavy.scenes[0].id = "b".into();
    assert!(!cached(&heavy), "the cache ignored the weight");
}

#[test]
fn scene_start_must_follow_the_scenes_before() {
    let scene = |first: usize| json!({"id": "s", "first": first, "frames": 10, "phase": 0.0, "under": [], "over": []});
    for (second, fine) in [(10, true), (0, false), (11, false)] {
        let json = json!({"width": 320, "height": 180, "fps": 30, "fonts": {}, "scenes": [scene(0), scene(second)], "audio": []});
        let (film, dir) = film(&json.to_string());
        let all = problems(&film, dir.path());
        assert_eq!(all.is_empty(), fine, "{second}: {all}");
        assert!(fine || all.contains("`first`") && all.contains("10"), "{all}");
    }
}

#[test]
fn line_break_in_text_refused() {
    for text in ["one\ntwo", "one\r", "one\u{2028}two"] {
        let node = json!({"kind": "text", "font": "jost", "size": 20, "w": 100, "h": 20, "spans": [{"text": text, "color": "#000"}]});
        refused(jost(), node, "line break");
    }
}

#[test]
fn gradient_without_a_box_refused() {
    let fill = gradient(180.0, "#ff0000", "#0000ff");
    let span = json!([{"text": "x", "color": fill}]);
    for node in [
        json!({"kind": "rect", "h": 10, "fill": fill}),
        json!({"kind": "rect", "w": 10, "fill": fill}),
        json!({"kind": "path", "d": "M0 0H9V9Z", "fill": fill}),
        json!({"kind": "text", "font": "jost", "size": 20, "spans": span}),
        json!({"kind": "text", "font": "jost", "size": 20, "w": 150, "spans": span}),
    ] {
        refused(jost(), node, "width and height");
    }
}

/// A white picture with a shadowed rectangle from (40, 40) to (140, 140).
fn shadowed(fill: Value, y: f32, radius: f32, blur: f32) -> (TempDir, std::path::PathBuf) {
    let shadow = json!({"dy": 10, "blur": blur, "color": "#000000"});
    shot(json!([
        {"kind": "rect", "w": 320, "h": 180, "fill": "#ffffff"},
        {"kind": "rect", "x": 40, "y": y, "w": 100, "h": 100, "radius": radius, "fill": fill, "shadow": shadow}
    ]))
}

#[test]
fn no_shadow_inside_a_translucent_fill() {
    let fills = [
        (json!("#ff000000"), [255, 255, 255]),
        (json!("#ff000080"), [255, 127, 127]),
        (gradient(180.0, "#ff000000", "#ff000000"), [255, 255, 255]),
        // Only one stop lets the background through.
        (json!({"linear": {"angle": 90, "stops": [[0, "#ffffff"], [0.9, "#ffffff"], [1, "#ffffff00"]]}}), [255, 255, 255]),
    ];
    for (fill, want) in fills {
        let (_dir, png) = shadowed(fill.clone(), 40.0, 20.0, 20.0);
        // Just inside the left and bottom edges, and in the middle.
        for (x, y) in [(44, 90), (90, 136), (90, 90)] {
            let got = pixel(&png, x, y);
            assert!(near(got, want), "{fill} at ({x}, {y}): {got:?}, wanted {want:?}");
        }
        // Below the box, and beside its rounded corner, the shadow stays.
        for (x, y) in [(90, 144), (43, 137)] {
            let got = pixel(&png, x, y);
            assert!(got[0] < 225, "{fill} at ({x}, {y}): no shadow, {got:?}");
        }
    }
}

#[test]
fn the_cut_shadow_has_a_smooth_edge() {
    // The bottom edge halves the pixel row 140: white above it, the sharp shadow below.
    let (_dir, png) = shadowed(json!("#00000000"), 40.5, 0.0, 0.0);
    let got = pixel(&png, 90, 140);
    assert!(got[0].abs_diff(128) < 20, "{got:?}");
}
