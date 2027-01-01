//! An export reads the videos themselves. It shows the same frames as the converted copies from which the editor draws.
mod common;

use agentframes::project::film;
use agentframes::project::variant;
use common::filmed::{export, project, record, Picture};
use common::{ffmpeg, TempDir};
use serde_json::json;

const W: usize = 320;
const H: usize = 180;
const LONG: usize = 300;

#[test]
fn the_same_frames_as_from_a_copy() {
    let dir = TempDir::new();
    let (made, clip) = (dir.join("made.mp4"), dir.join("clip.mp4"));
    record(&made, LONG, None, |n| Picture::textured(W, H).numbered(n));
    // Larger than the film, at 24 frames in uneven steps, with key frames far apart and colours that have to be converted.
    let odd = "fps=24,setpts='PTS+0.004*mod(N,3)/TB',scale=480:270:flags=bicubic:out_color_matrix=smpte170m";
    let (from, to) = (made.to_str().unwrap(), clip.to_str().unwrap());
    let tags = ["-colorspace", "smpte170m", "-c:v", "libx264", "-crf", "8", "-g", "250", "-bf", "3", "-fps_mode", "passthrough"];
    ffmpeg(&[&["-i", from, "-vf", odd][..], &tags, &[to]].concat());

    // One clip as the engine copies it and, over its lower half, the same video as an element that is turned a little.
    let screen = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H });
    let over = json!({ "id": "over", "kind": "video", "src": "clip.mp4", "in": 2.37, "x": 160, "y": 90, "w": 160, "h": 90, "rotation": 1 });
    // A third part of the same file at the same time.
    let small =
        json!({ "id": "small", "kind": "video", "src": "clip.mp4", "in": 0.5, "x": 0, "y": 90, "w": 160, "h": 90, "opacity": 0.999 });
    let clips = json!([{ "id": "c", "slot": "screen", "src": "clip.mp4", "in": 1.21, "look": { "contrast": 0.2 } }]);
    let scenes = json!([{ "id": "a", "layout": "main", "length": 7, "clips": clips }]);
    let p = project(&dir, (W, H), json!([screen, over, small]), json!({ "scenes": scenes }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (210, vec![]));
    let copies = || {
        std::fs::read_dir(dir.join(".agentframes/cache/clips"))
            .map_or(0, |all| all.filter(|file| file.as_ref().unwrap().path().extension().is_some_and(|end| end == "mp4")).count())
    };
    assert_eq!(copies(), 0, "an export converts nothing");

    let output = &variant::outputs(&p.script).unwrap()[0];
    // Also where a chunk of the render begins.
    for n in [0, 1, 2, 49, 50, 51, 69, 70, 71, 99, 100, 101, 139, 140, 141, 208, 209] {
        let file = dir.join("one.jpg");
        std::fs::write(&file, film::picture(&p, output, (n as f64 + 0.01) / 30.0, W, None).unwrap()).unwrap();
        let (copied, read) = (Picture::read(&file, (W, H)), &pictures[n]);
        let apart = copied.rgb.iter().zip(&read.rgb).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / copied.rgb.len() as f64;
        assert!(apart < 4.0, "frame {n} is {apart:.1} levels apart");
        assert_eq!(copied.number(), read.number(), "frame {n}");
        // The blocks of the elements, one of which changes with every number.
        for left in [6, 166] {
            let block = (94..100).flat_map(|y| (left..left + 148).map(move |x| (x, y)));
            let apart = block.map(|(x, y)| f64::from(copied.pixel(x, y)[1].abs_diff(read.pixel(x, y)[1]))).sum::<f64>() / (6.0 * 148.0);
            assert!(apart < 12.0, "the element in frame {n} is {apart:.1} levels apart");
        }
    }
    assert!(copies() > 0);
}

#[test]
fn a_damaged_file_is_told() {
    let dir = TempDir::new();
    record(&dir.join("whole.mp4"), 90, None, |n| Picture::textured(W * 2, H * 2).numbered(n));
    let mut bytes = std::fs::read(dir.join("whole.mp4")).unwrap();
    let third = bytes.len() / 3;
    bytes[third..third + third / 2].iter_mut().enumerate().for_each(|(i, byte)| *byte = ((i * 7919) >> 3) as u8);
    std::fs::write(dir.join("clip.mp4"), bytes).unwrap();
    let screen = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H });
    let scenes = |src: &str| json!([{ "id": "a", "layout": "main", "length": 3, "clips": [{ "id": "c", "slot": "screen", "src": src }] }]);
    let p = |src: &str| project(&dir, (W, H), json!([screen]), json!({ "scenes": scenes(src) }));
    // The second time every frame comes from the cache.
    for _ in 0..2 {
        let (pictures, found) = export(&p("clip.mp4"));
        assert_eq!(pictures.len(), 90);
        assert_eq!(found.iter().map(|one| one.code).collect::<Vec<_>>(), ["clip-damaged"], "{found:#?}");
    }
    assert_eq!(export(&p("whole.mp4")).1, []);
}
