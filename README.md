# AgentFrames

AgentFrames is a video renderer written in Rust. You describe a film in JSON, and it draws the frames with Skia and encodes an MP4 through FFmpeg. No browser is involved.

It exists because exporting with HyperFrames, which captures HTML frame by frame in Chrome, is slow. The JSON is plain data with explicit pixels and times, so that AI agents can write it.

**Status: proof of concept, built and measured on one film.** The source code is not in this repository yet. The first commit holds only this README and [AGENTS.md](AGENTS.md), so the commands below will work once the code is published. AGENTS.md explains how a frame is made and why the main decisions were taken.

## Requirements

- Linux on an x86-64 CPU. The program picks AVX-512, AVX2 or SSE4.1 at run time.
- A stable Rust toolchain.
- `ffmpeg` with libx264, and `ffprobe`, on the `PATH`.

## Build and render

```bash
cargo build --release    # the first build downloads a prebuilt Skia
./target/release/agentframes render film.json -o film.mp4
```

A small `film.json`, two seconds long, in which a rounded box fades in:

```json
{
  "width": 1920, "height": 1080, "fps": 30, "fonts": {}, "audio": [],
  "scenes": [{
    "id": "intro", "first": 0, "frames": 60, "phase": 0, "over": [],
    "under": [
      { "kind": "rect", "w": 1920, "h": 1080, "fill": "#101820" },
      { "kind": "rect", "x": 760, "y": 440, "w": 400, "h": 200, "radius": 24, "fill": "#f2aa4c",
        "tweens": [{ "prop": "opacity", "from": 0, "to": 1, "at": 0, "dur": 0.5, "ease": "power2Out" }] }
    ]
  }]
}
```

Useful options: `--scale 2` renders this 1080p film in 4K, and `--cache DIR` re-renders only the scenes whose content changed. `agentframes frame film.json 1.5 out.png` saves the frame at 1.5 seconds as a picture.

## Encoders

Choose one with `--encoder`:

| Name | Use |
|---|---|
| `x264` | The default, with the same settings as HyperFrames |
| `x264-quick` | Faster; files are about 36% larger than with `x264` |
| `x264-<preset>` | The `x264` settings with another libx264 preset, such as `x264-veryfast` |
| `vaapi` | H.264 on the GPU |
| `lossless` | A reference for judging quality |
| `null` | Times the drawing alone; the video is not usable |

## Speed

Export times for one 59-second film on a Ryzen 7 8845HS (16 threads). The film is not public.

| Export | HyperFrames 0.9.65 | AgentFrames |
|---|---|---|
| 1080p, x264 | 35.7 s | 7.3 s |
| 1080p, GPU encoder | 32.1 s | 4.6 s |
| 1080p, one caption edited | 35.7 s (full render) | 1.9 s |
| 4K, x264, same encoder settings | 195 s | 20 s |
| 4K, `x264-quick` | – | 11.2–11.9 s on a quiet machine |

The 1080p numbers are medians of three rounds on a busy machine. HyperFrames in 4K was measured once.

## Limits

- HyperFrames HTML is not converted. The test film was transcribed by hand, and that is the main cost of using the engine.
- A scene can hold one video clip. It must be opaque, unscaled and at an even position.
- ARM and other physical CPUs are untested.
