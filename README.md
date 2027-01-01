# AgentFrames

AgentFrames makes videos from data. A film is a folder with two JSON files, one for what it says and one for how it looks. An AI agent writes them from the command line or over MCP, you correct them in a local editor, and a renderer in Rust draws the frames with Skia and encodes an MP4 through FFmpeg. No browser takes part in the export.

It exists because exporting with HyperFrames, which captures HTML frame by frame in Chrome, is slow.

**Status: early.** Films with several videos over each other, transitions, voice, captions and music work.

## Requirements

- Linux, or Windows 10 and 11, on an x86-64 CPU. The program picks AVX-512, AVX2 or SSE4.1 at run time.
- A stable Rust toolchain, for building it; on Windows the one for MSVC, with the Visual Studio Build Tools, and on Linux the headers of two libraries (`sudo apt install libfontconfig-dev libfreetype-dev`).
- `ffmpeg` with libx264, and `ffprobe`, on the `PATH`. On Windows `winget install Gyan.FFmpeg` puts them there, for terminals opened afterwards.

## Make a film

Install it for your user account. This builds the program from source, which takes some minutes:

```bash
npm install -g --install-links github:sanglant/agentframes    # or: cargo install --locked --git https://github.com/sanglant/agentframes
```

npm needs `--install-links` here: without it npm 10 links to a folder that it then deletes.

To update an installation made with npm, build the package in a clone of this repository and install the file. The npm command above fails when AgentFrames is already installed, and npm 10 then removes the old version too.

```bash
git clone https://github.com/sanglant/agentframes && cd agentframes    # or `git pull` in the clone you have
npm pack                                      # builds the program and prints the name of the file
npm install -g ./agentframes-0.1.0.tgz
```

Agents that were open keep the old version until they are started again.

On Windows use the program for Windows and not the one for Linux inside WSL. In WSL every look at a film under `/mnt/c` is slow, and Claude Code has a login of its own there, apart from the one in Windows. Before an update close the editor and the agents that use it, because Windows does not replace a program that runs. If PowerShell refuses to run scripts, call `agentframes.cmd`.

Then, in any folder:

```bash
mkdir my-film && cd my-film
agentframes                                   # opens the film of this folder, or begins one
agentframes render .                          # writes out/en-wide.mp4
```

In an empty folder `agentframes` makes a small film to start from and opens the editor in your browser. Where a film lies already, it opens that. Beside other files, such as your recordings, it asks first and touches none of them.

`agentframes schema` prints how a film is written, and `agentframes help` lists all commands.

## Let an agent work on it

For Claude Code, in the folder where you keep the film:

```bash
claude mcp add agentframes -- agentframes mcp                 # Linux, and Windows after `cargo install`
claude mcp add agentframes -- cmd /c agentframes mcp          # Windows after `npm install`
```

It works on the film in the folder where Claude Code runs; `agentframes mcp /path/to/my-film` names another one. Any other MCP client can start the same command. The tools are `guide`, `new`, `get`, `edit`, `check`, `import`, `add_language`, `add_format`, `assets`, `listen`, `look`, `tighten`, `beats`, `velocity`, `transcribe`, `speech_programs`, `timeline`, `frame`, `render`, `history`, `undo`, `effects`, `templates`, `save_template`, `open`, `notes`, `answer_note`, `add_note` and `remove_note`. Answers are short and name what tells more, and many moments of a film or a video come in one picture, so that an agent can go through a film without paying for every frame. An agent without MCP uses the commands with `--json`.

The editor and the agent can work at the same time. Every change goes into one history, a change of the same value by both is refused instead of overwritten, and each can be undone.

## Motion, effects and transitions

A film is data, but it can do much of what is otherwise written in code: 35 eases with springs, elastic and bounce, loops, letters and words that come one after the other, colours, sizes and paths that turn into others, 70 effects on any layer (colour, blur, transform, distort, noise, motion such as shakes and beats, styles such as VHS, cartoon and neon), masks in shapes or by another layer, blend modes, motion blur and 32 transitions, among them cut-out stickers and torn paper. `agentframes effects` lists them with their values, `agentframes effects blur` those that fit a word, and the editor shows each on your own picture before you choose it.

## Stabilized videos and a focus that follows

A clip can be stabilized, up to a camera as on a tripod, and its crop can follow a face or any other thing: calmly, as a person with a camera would, or locked, so that the thing stays in one place, in one size and upright while the world moves around it. It also goes to places of a screen recording and back. Faces are found on your computer by a small network inside the program; nothing is sent or downloaded. "A focus that follows" in `agentframes schema` has all of it.

**On a surface in a video**: a text, a picture or another video can lie on a billboard, a screen or a wall in a recording. Mark its four corners once, in the editor or as numbers; the program follows the surface and keeps what lies on it in the right perspective while the camera moves. "On a surface in a video" in `agentframes schema` has all of it.

**For edits to music**: clips, videos and tracks play slower and faster, also along a ramp, with their pitch or like tape; `velocity` writes the ramp from the beats of a track, slow on the beat and fast between. A camera goes over a scene to any element and back. Cuts can punch in, match a face or thing over the cut, or let the sound come before the picture (J cut) or stay after it (L cut). People and things are cut out of videos and pictures, stand before a text, or jump in first in a cutout transition. Every element can have a mask in a shape that moves.

## Your own files, styles, templates and skills

What belongs to you and not to one film lies in a library: `~/.local/share/agentframes`, on Windows `%LOCALAPPDATA%\agentframes`, or where `AGENTFRAMES_HOME` says.

- **`assets/`**: sounds, videos and pictures for all your films, such as those you bought and must not pass on. A film names them `user:whoosh.mp3` and never copies them. Describe a file in the Media panel, with when to use it and when not; the agent reads that and suggests it in the script, where you listen, add or dismiss.
- **`styles/`**: how a film looks and sounds, saved from one and used in others (the tab Styles).
- **`templates/<name>/`**: whole films from which others begin, for a brand or a series: layouts, logo, music and example scenes. Save one in the tab Styles or with `save-template`, and begin from it with `agentframes new <folder> --template <name>`, or ask your agent to.
- **`skills/<name>/SKILL.md`**: how your agent should work, chosen for each film beside the notes. A film can have skills of its own in `skills/`. What came with a film is kept from the agent until you have read and allowed it.

## For TikTok, Reels and Shorts

`add-format --platform tiktok,reels,shorts` or "Export" makes an upright output with everything where the apps leave it free. The editor shows their header, captions and buttons over the picture while you rest on "Platforms", or always, and `check` warns about texts and pictures that would be covered. The zones for ordinary posts are measured, because no platform publishes them.

## Sound

Every voice, clip and track has an equalizer, evenness, room, width and sides, which you hear while you change them. Music makes way for speech only in the tones of speech, so it keeps its bass. If you want more of it, the tones "Deep" and "Warm" add overtones, by which one hears the bass on a phone too.

`--surround` also writes the film with 5.1 sound, for YouTube, Vimeo and televisions with speakers around you: speech from the middle, places and rooms from all sides. On phones it is no better than the usual file.

## HDR

`--hdr` writes `<name>-hdr.mp4` (HEVC in HLG), in which clips that a phone recorded in HDR keep their bright parts. Texts and graphics look as in the usual film. Good for YouTube and phones with an HDR screen; export the usual film as well for TikTok and for other screens. It needs an ffmpeg with libx265 and has not been tried with a clip of a real phone yet.

## Tell the agent what to change

In the editor press `C` and click an element, a clip or a moment on the timeline, and write what you want: "too linear", "let these fade in and up". In the Script view every scene has a field for it, and the film has a brief on top. Then send the notes; the agent changes the film, answers each one, and you see its changes as they come.

- **An agent opened the editor** (it ran `agentframes open` or used the tool `open`): the notes go to it, into the conversation you are in.
- **You opened the editor:** choose Claude Code, Codex or Antigravity (`agy`) among those on your `PATH`. The program runs in the background with your account and its own limits, and the next notes continue the same conversation. It needs a login of its own: if it says "Not logged in", run `claude` in a terminal and type `/login`. The login of the Claude app does not count, and that of Windows does not in WSL.

A program that was started from the editor may use other files and commands in the film's folder without asking. Codex and Antigravity keep it there with their sandboxes, Antigravity without network. Claude Code runs in its `auto` mode, in which it judges every command itself; it is told to stay in the folder, but nothing forces it to. The history of the film can undo changes of the film, not of other files.

The notes lie in `notes.json` beside the film.

## Speech to text

`agentframes transcribe` writes down what is said with the time of each word, for captions that fit. The recognizer is a program of its own that you install; AgentFrames downloads nothing. Choose one for a film with `"speech"` in `script.json`:

| `speech` | Download | Word times | License |
|---|---|---|---|
| `tinyasr` (default) | about 35 MB for each group of languages | yes | GPL-3.0 |
| `whisper` | 190 MB (`small-q5_1`) to 1.6 GB (`large-v3-turbo`) | yes | MIT |
| `kirinki` | 133 MB for 12 languages | no, estimated | Apache-2.0 |

`agentframes speech` shows which are installed and which files belong into which folder. All three are built from source:

- **TinyASR:** in [its repository](https://github.com/dkaraush/tinyasr) run `cargo build --release --features c-api`, then `cc -O2 -Iinclude /path/to/agentframes/speech/tinyasr.c target/release/libtinyasr.a -lm -lpthread -ldl -o agentframes-tinyasr`. Unpack `silero_vad.onnx.gz` and the models of your languages, such as `pl-cs-sk.tzf.gz`, with `gunzip`.
- **Whisper:** build `whisper-cli` in [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and download a [`ggml` model](https://huggingface.co/ggerganov/whisper.cpp).
- **Kirinki:** build `kirinki_cli` in the `cpp` folder of [its repository](https://github.com/Feanor-Labs/kirinki) and unpack `portable/kirinki-global-v1.zip` from [its model page](https://huggingface.co/FeanorLabs/Kirinki-Global).

The three connections were written from the documentation of these programs and tested with stand-ins, not with the programs themselves.

`node compare-speech.mjs` runs all that are installed on narration whose words are known, and shows wrong words, how far the word times are off, speed and memory.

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

Useful options: `--fps 60` renders a project smoother than its own frame rate, `--scale 2` renders this 1080p film in 4K, and `--cache DIR` re-renders only the scenes whose content changed. A project always uses its own cache. `agentframes frame film.json 1.5 out.png` saves the frame at 1.5 seconds as a picture.

## Encoders

Choose one with `--encoder`:

| Name | Use |
|---|---|
| `x264` | The default for a `film.json`, with the same settings as HyperFrames |
| `x264-quick` | The default for a project. Faster; files are about 36% larger than with `x264` |
| `x264-<preset>` | The `x264` settings with another libx264 preset, such as `x264-veryfast` |
| `vaapi` | H.264 on the GPU, only on Linux |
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

## Work of others in here

- YuNet, the network that finds faces, by Shiqi Yu and others: its numbers (`src/vision/yunet.bin`) are part of the program, under the MIT license (`src/vision/LICENSE-YuNet`). They were taken from `face_detection_yunet_2023mar.onnx` of the OpenCV Zoo, SHA-256 `8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4`, by `src/vision/pack-yunet.py`. `tests/fixtures/face.bgr` is cut out of a portrait of Eileen Collins by NASA, which is in the public domain.
- Two networks of Google MediaPipe that cut people and things out of a picture: `selfie_segmenter` (`src/vision/selfie.bin`, from the file with SHA-256 `191ac9529ae506ee0beefa6b2c945a172dab9d07d1e802a290a4e4038226658b`) and `magic_touch` (`src/vision/touch.bin`, SHA-256 `e24338a717c1b7ad8d159666677ef400babb7f33b8ad60c4d96db4ecf694cd25`), under the Apache License 2.0 (`src/vision/LICENSE-MediaPipe`). Their numbers are unchanged but stand in another order, made by `src/vision/pack-mediapipe.py`. Google does not say with which pictures of things other than people `magic_touch` was trained.
- Jost, the font of the first film, under the Open Font License (`tests/fixtures/fonts/OFL.txt`).

## Limits

- HyperFrames HTML is not converted. The test film was transcribed by hand, and that is the main cost of using the engine.
- MPEG transport streams (`.ts`) and `.mpg` files have to be converted to MP4 first.
- ARM and other physical CPUs are untested.
- On Windows letters are drawn by DirectWrite and on Linux by FreeType, so their edges differ a little between the two.
