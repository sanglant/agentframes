# AgentFrames

AgentFrames makes videos from data. A film is a folder with two JSON files, one for what it says and one for how it looks. An AI agent writes them from the command line or over MCP, you correct them in a local editor, and a renderer in Rust draws the frames with Skia and encodes an MP4 through FFmpeg. No browser takes part in the export.

It exists because exporting with HyperFrames, which captures HTML frame by frame in Chrome, is slow.

**Status: early.** Films with one clip at a time, voice, captions, music and hard cuts work. Transitions, several clips at once and editing on the picture do not exist yet.

## Requirements

- Linux on an x86-64 CPU. The program picks AVX-512, AVX2 or SSE4.1 at run time.
- A stable Rust toolchain.
- `ffmpeg` with libx264, and `ffprobe`, on the `PATH`.

## Make a film

```bash
cargo build --release                         # the first build downloads a prebuilt Skia
export PATH="$PWD/target/release:$PATH"

agentframes new my-film                       # a small film to start from
agentframes open my-film                      # the editor in your browser
agentframes render my-film                    # writes my-film/out/en-wide.mp4
```

`agentframes schema` prints how a film is written, and `agentframes help` lists all commands.

## Let an agent work on it

For Claude Code, in the folder where you keep the film:

```bash
claude mcp add agentframes -- /path/to/agentframes mcp /path/to/my-film
```

Any other MCP client can start the same command. The tools are `guide`, `new`, `get`, `edit`, `check`, `frame`, `render`, `history` and `undo`. An agent without MCP uses the commands with `--json`.

The editor and the agent can work at the same time. Every change goes into one history, a change of the same value by both is refused instead of overwritten, and each can be undone.

## The engine alone

The renderer also takes a single `film.json` with explicit pixels and times:

```bash
agentframes render film.json -o film.mp4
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

Useful options: `--scale 2` renders this 1080p film in 4K, and `--cache DIR` re-renders only the scenes whose content changed. A project always uses its own cache. `agentframes frame film.json 1.5 out.png` saves the frame at 1.5 seconds as a picture.

## Encoders

Choose one with `--encoder`:

| Name | Use |
|---|---|
| `x264` | The default for a `film.json`, with the same settings as HyperFrames |
| `x264-quick` | The default for a project. Faster; files are about 36% larger than with `x264` |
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
- One video clip is visible at a time, opaque and inside the picture. In a `film.json` it must also have the exact size of its box and an even position.
- MPEG transport streams (`.ts`) and `.mpg` files have to be converted to MP4 first.
- ARM and other physical CPUs are untested.
