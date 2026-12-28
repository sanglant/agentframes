# AgentFrames — agent guide

A native video renderer in Rust: a film described in JSON goes in, an MP4 comes out, with no browser. It exists because exporting with HyperFrames (HTML captured frame by frame in Chrome) is slow. Status: proof of concept on one film.

## Goal and requirements

- **Faster than HyperFrames at the same picture.** Target set by the user: the 59 s test film in 4K, encoded with **x264**, in 12 s. Met on a quiet Ryzen 7 8845HS (16 threads).
- **One binary for any x86-64 CPU.** Hot loops choose AVX-512, AVX2 or SSE4.1 at run time through `#[multiversion]`; keep `target-cpu` out of the build flags.
- **Agents write the film.** The JSON is the interface for them, so it stays plain data with explicit pixels and times.
- **Wanted later:** preview and manual corrections in an HTML page served by a local server. The user asked for this; nothing is built or designed.

## Setup

The test film lives in the sibling repo `../grank-videos/global-dashboard-linkedin`. Its `assets/timeline.json` and `assets/vo/` are build output: run `npm run build` there after a fresh clone. `ffmpeg` with libx264 must be on the PATH.

```bash
python3 -m venv .venv && .venv/bin/pip install fonttools brotli
.venv/bin/python fonts.py          # brand woff2 -> fonts/*.ttf
cargo build --release              # the first build downloads a prebuilt Skia
node export-linkedin.mjs           # writes film.json; needs the binary to measure text
./target/release/agentframes render film.json -o out/film.mp4 --scale 2 --encoder x264-quick
```

Encoders: `x264` (HyperFrames' own settings, for fair comparisons), `x264-quick` (the fast one), `vaapi`, `lossless` (reference for quality), `null` (times the drawing alone). `--cache DIR` re-renders only scenes whose content changed.

## How a frame is made

1. `validate.rs` checks the film (called as `render::validate`), then `render.rs` cuts scenes into chunks. Each chunk is drawn and encoded on its own, several at a time, and the pieces are joined without re-encoding.
2. `draw.rs` draws the layers with Skia, the library Chrome uses, which is why the result can match HyperFrames.
3. `frame.rs` keeps two plates, `under` and `over` the recording, and repaints only the boxes whose nodes changed. Blending happens in YUV; the recording never passes through RGB.
4. `video.rs` runs `ffmpeg` processes for decoding, encoding, audio and joining. `tiles.rs` tracks the changed squares.

`model.rs` is the film format. The engine is a library (`lib.rs`); `main.rs` only reads arguments and prints. `export-linkedin.mjs` is the only example of writing one.

## Verifying a change

`cargo test --release` checks the engine's handling of input and what the shapes draw (`tests/engine.rs`, `tests/drawing.rs`); speed and picture quality are checked by the picture and the clock.

- **Same pixels:** render with `--encoder lossless` before and after, and compare `ffmpeg -v error -i F.mp4 -map 0:v -f md5 -`. An optimisation keeps the hash.
- **Changed pixels on purpose:** `node compare.mjs <film.mp4> <hyperframes.mp4>` prints PSNR per scene. The film scores about 40 dB in 1080p and 4K; the intro is lowest at about 36. Then look at decoded frames.
- **Speed:** `./quiet-bench.sh 3 x264-quick` for 4K; `node bench.mjs 3` against HyperFrames in 1080p. Other programs on this machine often take a third of the CPU, so compare CPU seconds and the "other programs" column, not wall time alone.

## Measured (59 s film, Ryzen 7 8845HS)

| Export | HyperFrames 0.9.65 | AgentFrames |
|---|---|---|
| 1080p, x264 | 35.7 s | 7.3 s |
| 1080p, GPU encoder | 32.1 s | 4.6 s |
| 1080p, one caption edited | 35.7 s (full render) | 1.9 s |
| 4K, x264, same encoder settings | 195 s | 20 s |
| 4K, `x264-quick` | – | 11.2–11.9 s on a quiet machine |

1080p numbers are medians of three rounds on a busy machine. HyperFrames in 4K was measured once.

## Decisions and gotchas

- **The CPU encodes 4K, not the GPU.** This GPU's H.264 encoder alone needs 13.7 s for the film, so it cannot meet the target.
- **`x264-quick` is `ultrafast` at CRF 15 plus CABAC, deblocking, AQ and mbtree.** On this film it matches `veryfast` in quality for about a third less encoder CPU. Files are about 36% larger than with `x264`. The settings were tuned on screen-recording footage only.
- **Recordings are read as BT.601** because x11grab leaves them untagged, and converted to BT.709 in `to_bt709`. A clip tagged BT.709 needs `"matrix": "bt709"`, or `validate` refuses it.
- **Sideways upscaling sums are halved** before they go into `i16`: the bicubic overshoot on white overflowed and left black dots on sharp edges.
- **Mono narration is copied to both channels with `pan`.** FFmpeg's own mono-to-stereo step lowers it by 3 dB.
- **CSS and Skia place text differently.** Skia puts half of the letter spacing before the first glyph, and Chrome rounds the baseline; `Shape::Text` corrects both.
- **Pictures move by whole pixels** while unscaled, and large shadows are drawn small and enlarged. Both are speed choices that cannot be seen in motion.

## Limits

- The recording has to sit at an even position, unscaled relative to the film, opaque, and with one recording per scene.
- Nothing converts HyperFrames HTML. The test film was transcribed by hand in 187 lines, and that is the main cost of using the engine.
- The test recording is 1600x900, so in 4K it is enlarged; only text and graphics gain sharpness.
- ARM and other physical CPUs are untested.

## Open questions for the user

- What comes next: an automatic export from the `template/` of `grank-videos`, or the HTML preview. The suggestion so far is the export, checked on `global-dashboard-demo`, with HyperFrames kept for preview.
- Whether to link libx264 into the process. It would skip copying about 22 GB of frames through pipes per 4K export. It needs the `libx264-dev` headers, and distributing the program would then fall under the GPL.

## Knowledge

`docs/knowledge/` holds what the code cannot show: decisions with their reasons, and gotchas. Before changing an area you don't know, search `docs/` for it. Fix a doc your change makes wrong.

Learned a decision with its reason, or a gotcha? Add it to the `docs/knowledge/` doc that owns the topic; create one only if none does, copying a sibling's shape and listing it in its parent's `## Children`. State what is, anchored to a path or symbol; no dates or session reports.
