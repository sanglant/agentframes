mod common;

use std::path::{Path, PathBuf};

use agentframes::app;
use agentframes::project::film::{self, Export};
use agentframes::project::{review, variant, Project};
use common::{ffmpeg, pixel, TempDir};
use serde_json::{json, Value};

/// Two scenes of one second on black, with these elements over the whole film.
fn project(dir: &TempDir, elements: Value) -> Project {
    let back = json!({"id": "back", "kind": "rect", "w": "fill", "h": "fill", "fill": "#000000"});
    let scene = |id: &str| json!({"id": id, "layout": "main", "length": 1});
    let script = json!({
        "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{"name": "wide", "w": 320, "h": 180}],
        "scenes": [scene("a"), scene("b")], "elements": elements, "master": null,
    });
    let template = json!({"tokens": {}, "layouts": {"main": {"formats": ["wide"], "elements": [back]}}});
    Project { dir: dir.path().into(), script, template }
}

fn export(p: &Project) -> PathBuf {
    let output = variant::outputs(&p.script).unwrap().remove(0);
    assert_eq!(review::check(p, std::slice::from_ref(&output)), []);
    let out = p.dir.join("out.mp4");
    film::export(p, &output, &out, &Export { encoder: "lossless".into(), ..Default::default() }, &|_| ()).unwrap();
    out
}

fn lumas(file: &Path, x: usize, y: usize) -> Vec<f64> {
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]);
    raw.chunks_exact(320 * 180 * 3 / 2).map(|frame| f64::from(frame[y * 320 + x])).collect()
}

/// Sixty frames a second, a millisecond clock and no colour tags: far from what the engine reads.
fn source(dir: &TempDir, name: &str, seconds: f64) {
    let graph = format!("color=black:s=640x480:r=60:d={seconds},format=yuv420p,geq=lum='30+N+X/16':cb=128:cr=128");
    let sound = format!("sine=f=300:d={seconds}");
    let out = dir.join(name);
    let args = ["-f", "lavfi", "-i", &graph, "-f", "lavfi", "-i", &sound, "-c:v", "libx264", "-qp", "1", out.to_str().unwrap()];
    ffmpeg(&args);
}

fn converted(dir: &TempDir) -> usize {
    let Ok(files) = std::fs::read_dir(dir.join(".agentframes/cache/clips")) else { return 0 };
    files.filter(|file| file.as_ref().unwrap().path().extension().is_some_and(|kind| kind == "mp4" || kind == "mkv")).count()
}

#[test]
fn a_video_over_two_scenes() {
    let dir = TempDir::new();
    source(&dir, "in.mkv", 3.0);
    let video = |rest: Value| {
        let mut all =
            json!({"id": "v", "kind": "video", "src": "in.mkv", "x": 100, "y": 40, "w": 160, "h": 90, "from": 0.5, "to": 1.5, "in": 0.5});
        all.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
        project(&dir, json!([all]))
    };
    // The middle of the box shows the middle of the source, whose frame number grows by two.
    let brightness = |n: usize, from: f64| 30.0 + (from * 60.0 + (n as f64 - 15.0) * 2.0) + 320.0 / 16.0;
    let out = export(&video(json!({"sound": 0})));
    for (n, got) in lumas(&out, 180, 85).into_iter().enumerate() {
        let want = if (15..45).contains(&n) { brightness(n, 0.5) } else { 16.0 };
        assert!((got - want).abs() <= 2.5, "frame {n}: {got}, wanted {want}");
    }
    let raw = ffmpeg(&["-i", out.to_str().unwrap(), "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]);
    let heard: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let loud = |from: f64, to: f64| heard[(from * 48000.0) as usize..(to * 48000.0) as usize].iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!(loud(0.1, 0.45) < 0.01 && loud(1.55, 1.9) < 0.01);
    // It goes on without a gap where one scene ends and the next begins.
    assert!((0..30).all(|i| loud(0.85 + f64::from(i) * 0.01, 0.86 + f64::from(i) * 0.01) > 0.08));

    // An export reads the file itself.
    assert_eq!(converted(&dir), 0);
    let out = export(&video(json!({"in": 1, "x": 0, "y": 0, "w": 320, "h": 180, "opacity": 0.5, "rotation": 180})));
    let got = lumas(&out, 160, 90)[20];
    let want = (brightness(20, 1.0) + 16.0) / 2.0;
    assert!((got - want).abs() <= 2.5, "{got}, wanted {want}");
    assert_eq!(converted(&dir), 0);

    // For the editor, cutting, moving, turning and resizing need no new conversion.
    let output =
        &variant::outputs(&json!({"languages": ["en"], "outputs": ["en-wide"], "formats": [{"name": "wide", "w": 320, "h": 180}]}))
            .unwrap()[0];
    for rest in [json!({}), json!({"in": 1, "x": 0, "y": 0, "w": 320, "h": 180, "opacity": 0.5, "rotation": 180})] {
        film::picture(&video(rest), output, 0.8, 320, None).unwrap();
        assert_eq!(converted(&dir), 1);
    }
}

#[test]
fn the_end_of_a_file_ends_the_video() {
    let dir = TempDir::new();
    source(&dir, "short.mkv", 0.6);
    let p = project(&dir, json!([{"id": "v", "kind": "video", "src": "short.mkv", "w": 320, "h": 180}]));
    let bright = lumas(&export(&p), 160, 90).iter().filter(|luma| **luma > 25.0).count();
    assert!((18..=19).contains(&bright), "{bright}");
    // Asked for more, it is an error.
    let p = project(&dir, json!([{"id": "v", "kind": "video", "src": "short.mkv", "w": 320, "h": 180, "to": 1.5}]));
    let found = review::check(&p, &variant::outputs(&p.script).unwrap());
    assert!(
        found.iter().any(|f| f.code == "clip-too-short" && f.scene.is_none() && f.message.starts_with("script/elements/v: ")),
        "{found:#?}"
    );
}

#[test]
fn the_focus_and_what_can_be_seen_through() {
    let dir = TempDir::new();
    // Red on the left, green on the right, and nothing in the upper half.
    let graph = "color=red:s=400x200:r=30:d=1,format=rgba,geq=r='if(lt(X,200),255,0)':g='if(lt(X,200),0,255)':b=0:a='if(lt(Y,100),0,255)'";
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        graph,
        "-c:v",
        "libvpx-vp9",
        "-pix_fmt",
        "yuva420p",
        "-b:v",
        "2M",
        dir.join("cut.webm").to_str().unwrap(),
    ]);
    for (focus, want) in [([0.0, 0.5], [255u8, 0, 0]), ([1.0, 0.5], [0, 255, 0])] {
        let blue = json!({"id": "sky", "kind": "rect", "w": 320, "h": 180, "fill": "#0000ff"});
        let p = project(
            &dir,
            json!([blue, {"id": "v", "kind": "video", "src": "cut.webm", "x": 100, "y": 0, "w": 100, "h": 100, "focus": focus}]),
        );
        let output = variant::outputs(&p.script).unwrap().remove(0);
        let png = dir.join("out.png");
        film::frame(&p, &output, 0.5, &png).unwrap();
        for (y, want) in [(20, [0, 0, 255]), (80, want)] {
            let got = pixel(&png, 150, y);
            assert!(got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 14), "focus {focus:?} at {y}: {got:?}, wanted {want:?}");
        }
    }
}

#[test]
fn the_timeline_and_where_things_are() {
    let dir = TempDir::new();
    source(&dir, "in.mkv", 3.0);
    let video = json!({"id": "v", "kind": "video", "src": "in.mkv", "x": 100, "y": 40, "w": 160, "h": 90, "from": 0.5, "to": 1.5, "rotation": 90,
        "motion": [{"id": "m", "tracks": {"x": [[0, 0], [1, 60, "none"]]}}]});
    let mut p = project(&dir, json!([video]));
    p.script["audio"] =
        json!([{"id": "hum", "src": "in.mkv", "role": "effect", "at": {"scene": "b", "offset": 0.25}, "in": 1, "out": 1.5}]);
    p.script["scenes"][1]["voice"] = json!({"text": "A plan."});
    p.script["scenes"][1]["elements"] =
        json!([{"element": {"id": "dot", "kind": "rect", "x": 10, "y": 20, "w": 30, "h": 40, "fill": "#ffffff", "from": 0.5}}]);
    common::write(&p, dir.path());
    let told = app::timeline(dir.path(), None).unwrap();
    assert_eq!((&told["seconds"], &told["w"], &told["scenes"][1]["from"]), (&json!(2.0), &json!(320), &json!(1.0)));
    let v = &told["elements"][0];
    assert_eq!([&v["id"], &v["from"], &v["to"], &v["source"]], [&json!("v"), &json!(0.5), &json!(1.5), &json!("film")]);
    let tween = &v["tweens"][0];
    assert_eq!(
        [&tween["prop"], &tween["to"], &tween["start"], &tween["end"], &tween["ease"]],
        [&json!("x"), &json!(60.0), &json!(0.5), &json!(1.5), &json!("none")]
    );
    let bars = told["scenes"][1]["elements"].as_array().unwrap();
    let bars: Vec<_> = bars.iter().map(|bar| (bar["id"].clone(), bar["source"].clone(), bar["from"].clone(), bar["to"].clone())).collect();
    assert_eq!(bars, [(json!("back"), json!("layout"), json!(1.0), json!(2.0)), (json!("dot"), json!("scene"), json!(1.5), json!(2.0))]);
    let hum = &told["audio"][0];
    assert_eq!([&hum["from"], &hum["to"]], [&json!(1.25), &json!(1.75)]);
    assert!((hum["seconds"].as_f64().unwrap() - 3.0).abs() < 0.05);
    assert_eq!((&told["scenes"][1]["voice"]["planned"], &told["scenes"][1]["voice"]["from"]), (&json!(true), &json!(1.5)));

    // Half way through its move the video is 30 px to the right, turned around its middle.
    let told = app::boxes(dir.path(), None, 1.0).unwrap();
    assert_eq!(told["scene"], "b");
    let find = |id: &str| told["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap().clone();
    let m: Vec<f64> = find("v")["matrix"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
    let at = |x: f64, y: f64| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    let close = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
    assert!(close(at(180.0, 85.0), (210.0, 85.0)) && close(at(100.0, 40.0), (255.0, 5.0)), "{m:?}");
    assert_eq!(
        (find("dot")["seen"].clone(), find("v")["seen"].clone(), find("dot")["source"].clone()),
        (json!(false), json!(true), json!("scene"))
    );

    let peaks = app::peaks(dir.path(), "in.mkv", 10).unwrap();
    assert!(peaks["peaks"].as_array().unwrap().iter().all(|peak| peak.as_f64().unwrap() > 0.08));
    assert!(app::thumb(dir.path(), "in.mkv", 1.0, 100).unwrap().starts_with(&[0xff, 0xd8]));
    assert!(app::thumb(dir.path(), "script.json", 0.0, 100).is_err());
}

/// The editor moves an element in the pixels of its scene, also while the camera is close.
#[test]
fn boxes_tell_where_the_camera_is() {
    let dir = TempDir::new();
    let over = json!({"id": "over", "kind": "rect", "x": 0, "y": 0, "w": 20, "h": 20, "fill": "#ffffff"});
    let mut p = project(&dir, json!([over]));
    p.script["scenes"][0]["camera"] = json!([{"at": 0, "box": [0, 0, 160, 90], "size": 1, "length": 0}]);
    common::write(&p, dir.path());
    let told = app::boxes(dir.path(), None, 0.5).unwrap();
    assert_eq!(told["camera"], json!([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]));
    let matrix = |id: &str| told["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap()["matrix"].clone();
    assert_eq!((matrix("back"), matrix("over")), (told["camera"].clone(), json!([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])));
}
