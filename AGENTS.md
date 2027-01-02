# AgentFrames — agent guide

Films from data, in Rust: a project of two JSON files goes in, an MP4 comes out, with no browser in the export. Agents edit it over MCP or the command line, a person in a local editor. It exists because exporting with HyperFrames (HTML captured frame by frame in Chrome) is slow. Status: early. Of `docs/superpowers/specs/2026-12-28-film-editor-design.md`, phases 1 and 2 are done without the two test films, and MCP and an editor exist.

## Goal and requirements

- **Faster than HyperFrames at the same picture.** Target set by the user: the 59 s test film in 4K, encoded with **x264**, in 12 s. Met on a quiet Ryzen 7 8845HS (16 threads).
- **One binary for any x86-64 CPU**, on Linux and on Windows. Hot loops choose AVX-512, AVX2 or SSE4.1 at run time through `#[multiversion]`; keep `target-cpu` out of the build flags.
- **Agents write the film.** The project's JSON is the interface for them; `src/project/guide.md` (`agentframes schema`) explains it and has to stay complete.
- **The editor is an editing room** with many layers over time, direct work on the picture, and a script view to plan a film first. The user asked for this; a form for texts is not enough.
- **Nothing is added unchecked.** Before a library, a model, an action or any other file from elsewhere goes in, look at who publishes it, its license, its code or content, its checksum at the source, and known faults (`cargo audit`). Fewer is better; actions are named by commit.
- **One set of actions.** Whatever the editor can change, MCP and the command line can change too, and the other way round: all three call `src/app.rs`. The one exception is allowing a skill, which only a person can do.

## Setup

The test film lives in the sibling repo `../grank-videos/global-dashboard-linkedin`. Its `assets/timeline.json` and `assets/vo/` are build output: run `npm run build` there after a fresh clone. `ffmpeg` with libx264 must be on the PATH.

```bash
python3 -m venv .venv && .venv/bin/pip install fonttools brotli
.venv/bin/python fonts.py          # brand woff2 -> fonts/*.ttf
cargo build --release              # the first build downloads a prebuilt Skia; needs the freetype and fontconfig headers
node export-linkedin.mjs           # writes film.json; needs the binary to measure text
./target/release/agentframes render film.json -o out/film.mp4 --scale 2 --encoder x264-quick
```

Encoders: `x264` (HyperFrames' own settings, for fair comparisons), `x264-quick` (the fast one), `vaapi`, `x265` (makes an HDR film; `x265-lossless` to judge one), `lossless` (reference for quality), `null` (times the drawing alone). `--cache DIR` draws only those chunks again in which a change can be seen.

## From project to film

1. `project/history.rs` is the only writer of `script.json` and `template.json`: operations against a revision, conflicts, undo.
2. `Project::typed` picks one output's variants, `compile.rs` turns it into the engine's `Film`, with the clips, voices and boxes beside it.
3. A clip that stands still is copied by the engine (`Scene::video`, fast). Every other clip and every `video` element becomes a `Shape::Video` node that Skia draws. `nodes.rs::is_plain` decides.
4. What a video shows of itself can change with every frame (`focus`, `stabilize`; types in `focus.rs`): `vision/` finds how the camera moves and where faces, things and surfaces are, `steer.rs` makes a window for each frame of it, and the engine shows that (`Reel::views`). The video is not converted again.
   - Speed: everything about a file stays in seconds of that file; `pace.rs` alone maps them to seconds that have played. A clip at another speed is prepared as a whole (`media::retimed`), its sound by `stretch.rs`.
   - `cutout.rs`, `vision/cut.rs`, `vision/matte.rs`: a person or thing without its background is two prepared videos, the picture and a light mask (`Wanted::is_matte`).
   - `vision/room.rs` lets an element hang in the room (`pin` without `corners`), and `vision/fresh.rs` cuts out what was not there at an earlier second, such as a hand.
   - `pin.rs`, `vision/surface.rs`, `plane.rs`: an element that lies on a flat surface in a video (`pin`) becomes one of the `pins` of the video's node, with the four corners of the surface for every frame; `draw::lay` paints it flat and reads it in perspective.
   - `camera.rs` moves a whole scene as one group (`camera::under`), but never captions and elements of the film. Punch in, match, J and L cut are no `Join`s: nothing of both pictures is mixed (`TransitionKind::is_cut`).
5. `media.rs` prepares clips: copies for the editor, and for an export (`Grade::Direct`) only what ffmpeg has to do while the file itself is read (`model::Raw`). `sound.rs` mixes everything into one WAV (`mixer.rs` in blocks of 30 s that stay in the cache, `level.rs` measures loudness and limits peaks, `tone.rs` has the equalizer, the compressor and the room, `surround.rs` the second film with 5.1 sound), `film.rs` puts them together and renders. `review.rs` is every check.
   - `synth.rs` makes the sound of a track with `synth` in place of `src`, when a project is read (`Project::typed`). From there on it is a file in the cache like any other. `SOUNDS` is the table of the sounds: one entry each.
6. `listen.rs` measures what can be heard (silence, speech, beats) and `cutting.rs` turns that into operations; `speech.rs` runs the recognizers, `subtitles.rs` writes SRT and chapters.
7. `project/notes.rs` keeps the person's notes to the agent, `agents.rs` starts Claude Code, Codex or Antigravity with them and reads what they do. `project/skills.rs` finds the skills that a film names, and asks the person about those that came with it.
8. `project/library.rs` finds the person's own files for all films (`user:whoosh.mp3`), in `AGENTFRAMES_HOME` or beside the speech programs; `about.rs` reads what is written about a file in `<file>.md`, and `notes.rs` keeps what an agent suggests of them.
   `styles.rs` keeps the look and sound of a film there for others, `templates.rs` whole films from which others begin.
9. `platform.rs` is the table of what TikTok, Reels and Shorts lay over a film; `project/standing.rs` tells where elements stand at a moment and finds those that would be covered.
10. `app.rs` has the actions as JSON; `main.rs`, `mcp.rs` and `server.rs` only translate. `brief.rs` shortens what agents get over MCP, see `docs/knowledge/agents/answers.md`. The page is `src/editor/`, plain scripts without a build step. It is compiled into the program (`PARTS` in `server.rs`), so rebuild after changing it.

What differs between Linux and Windows is in `system.rs` and its two files in `system/`: starting programs, paths, replacing files, processes, folders. Elsewhere stands at most a `cfg!(windows)` around a value or a line.

Generated files go to `<project>/.agentframes/`; nothing is written into assets but imported files and the descriptions beside them, and no export into the library. The WAV reaches the engine as the film's only `audio` clip.

`kept.rs` keeps what was made of an unchanged film or file in memory, such as the laid-out film of a revision. What long films need is in `docs/knowledge/long-films.md`.

## How a frame is made

1. `validate.rs` checks the film (called as `render::validate`), then `render.rs` cuts scenes into chunks. Each chunk is drawn and encoded on its own, several at a time, and the pieces are joined without re-encoding.
2. `draw.rs` draws the layers with Skia, the library Chrome uses, which is why the result can match HyperFrames.
3. `frame.rs` keeps two plates, `under` and `over` the recording, and repaints only the boxes whose nodes changed. Blending happens in YUV; the recording never passes through RGB.
4. `video.rs` runs `ffmpeg` processes for decoding, encoding, audio and joining. `tiles.rs` tracks the changed squares.

5. An HDR film goes another way from step 2 on: `frame/hdr.rs` draws every clip, once as always and once for the light of HDR clips, and `hdr.rs` makes HLG of both. See `docs/knowledge/hdr.md`.

6. `effects/` and `passage.rs` are tables: one entry holds the name, values, limits and code of an effect or a shader transition (`stencil.rs` is the table of the masks, `outline.rs` has the outlines that masks and transitions share), and the format, checks, guide, `agentframes effects`, MCP and the editor read them. A new one is one entry; `tests/everything.rs` then compares its picture in the editor, the export and 4K. `ease.rs` is the same for eases. `cargo run --release --example sheet -- out.png [name …]` draws them, `--example times` measures them.

`model.rs` is the film format. `export-linkedin.mjs` writes one directly, without a project.

## Verifying a change

`cargo test --release` (on every push also on Windows: `.github/workflows/test.yml`) covers the engine, the project format, clips, sound, checks, commands, MCP and the server; speed and picture quality are checked by the picture and the clock.

- **Same pixels:** render with `--encoder lossless` before and after, and compare `ffmpeg -v error -i F.mp4 -map 0:v -f md5 -`. An optimisation keeps the hash.
- **Changed pixels on purpose:** `node compare.mjs <film.mp4> <hyperframes.mp4>` prints PSNR per scene. The film scores about 40 dB in 1080p and 4K; the intro is lowest at about 36. Then look at decoded frames.
- **Speech programs:** `node compare-speech.mjs` compares the installed ones on ElevenLabs narration, all of it English.
- **Windows from Linux:** `cargo check --tests --target x86_64-pc-windows-msvc` finds what does not compile. It needs `rustup target add`, `CARGO_FEATURE_PURE=1`, and `CC_x86_64_pc_windows_msvc` as `clang-cl`. Only the workflow links and runs it.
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
- **A transition moves nothing in time** (`transition.rs`): the scene or clip before goes on under the new one, unlike in the design, where the film got shorter. Otherwise adding one would shift voice and music against the picture. Its first frames are an engine scene of their own in which every clip is drawn (`Pass::is_drawn`); afterwards the fast copy takes over.
- **A morph takes entrances and exits away** from the elements that both scenes have (`without_entrance`), also outside the transition, or they would jump where it ends.
- **Clip times get 1 ms of tolerance** in `media::filters`, because MKV, WebM and some MP4 files round to milliseconds; less makes every third frame disappear. Formats without an index (`.ts`, `.mpg`) are refused: ffmpeg's seek lands on wrong frames.
- **A baked zoom works on a copy exactly 1 or 2 times the box**, so that at rest it matches the clip without a zoom.
- **Videos among the elements are converted in pieces of 5 s and in their own shape** (`media::reel`); the engine picks the frames and the part shown. Otherwise every cut or resize in the editor would convert again. An export converts only what is cut out, plays at another speed, has a baked zoom or can be seen through.
- **What the editor asks for with every picture is kept in memory by size and time of change**: probes (`video::look`), the film (`history::read`), voices, small pictures (`live::Kept`). A picture opens no file of the project, which matters on Windows and in WSL. `history::read` trusts no file that is younger than two seconds.
- **The editor's picture is not the export's** (`frame::quick`): it is drawn in RGB at the size of the window, with fonts, pictures and frames of videos kept in memory (`live.rs`), in about 25 ms instead of 1.4 s. `tests/live.rs` compares it with the exact one. `Shared::live()` switches the frame memory on; an export must not use it. Changes that are not saved yet are drawn by `/api/draft`. The laid-out film and each checked scene are kept between frames (`project/ready.rs`): with many elements they took over 100 ms a frame, the drawing under 10. A new revision, or another size or time of a file that the project names, makes them again.
- **The film plays from small copies** (`Grade::Small`, `media::SMALL`), 540 pixels on the shorter side: a camera's file or its full copy takes 14 ms and more a frame to read, which is too slow beside a render, and starts slowly at every cut. `/api/copies` makes them ahead, one after the other. A picture at rest takes the full copy if it is there (`Grade::FullIfMade`) and never waits for one; the preview makes them, and `finish` in `play.js` then asks for the picture again. In small copies every clip is drawn, so `nodes.rs` puts its start on the frame that the film shows. The name of a full copy must stay as it is, or everybody's clips are converted again.
- **A new `ffmpeg` in `live.rs` costs 250 to 500 ms**, so one must not be started for frames that only come out of order: the player asks for four at once. It begins `BESIDE` frames early and goes on to a frame up to `NEAR` ahead. Another width is another video for it and starts one too, so `player.js` changes the width rarely.
- **Play uses the rendered preview if it shows the present film**, and draws otherwise. `renderAtRest` in `player.js` renders one 3 s after the last change, on Linux at low priority, and with `x264-preview`; only chunks in which a change shows are rendered again, and a film longer than `LONG` gets none. An export has another encoder and shares no scenes with it.
- **The features of `skia-safe` are chosen by what is published.** rust-skia publishes a built library only for a few sets; with only `svg` and `textlayout` the build compiles all of Skia. Look for the archive before changing the version or the features.
- **The npm package holds one program**, for Linux or Windows on x86-64. On Windows `npm/agentframes` is a script for Node that starts `agentframes.exe`, because npm makes the command from its first line. `prepare` builds it, so `npm install -g github:…` needs Rust while a package from the registry would not. Over an installed version that command fails with `ENOTEMPTY` and leaves none: npm 10 prepares a git source with a second `npm install`, which inherits `--global` and moves the same folder. Update with `npm pack` and the file. A package that is published should be built on an old distribution: the program needs the glibc of the machine that built it.
- **Speech recognizers are separate programs**, found in `~/.local/share/agentframes/speech/<name>`, on Windows `%LOCALAPPDATA%\agentframes\speech\<name>` (or `AGENTFRAMES_SPEECH`), and never downloaded by AgentFrames. TinyASR is under the GPL, so it must not be linked; `speech/tinyasr.c` is a program of its own. The user chose TinyASR as the default. The connections were written from documentation and tested only with stand-ins (`tests/kit.rs`).
- **Kirinki has no word times** (its timestamp heads were removed), so `Work::kirinki` gives it each stretch of speech alone and spreads the words over it.
- **A known text keeps its spelling** (`cutting::aligned`): a recognizer only gives it the times, or captions would show misheard names.
- **`Node::now(t)`** is the node with everything put in place that changes its shape (colours, paths, sizes), so drawing and bounds need not know about it. Loops are not unrolled: `Again::first(t)` maps the time into the first play.
- **Effects are painted at the resolution at which they are seen** (`draw::Easel`), so lengths are multiplied by `Field::k`. One that never changes is made once and moved by whole pixels.
- **Effects and transitions are loops in Rust, not SkSL** (`effects/rows.rs`): Skia interprets a shader on the CPU, and one read of the picture costs about 25 ms at 1080p, more than most whole effects take now.
- **Motion blur is the mean of up to 64 pictures** of one frame (`draw::expose`), one for each pixel of the way. A node that only moves is painted once and moved as a picture. No exposure goes over a jump (`draw::jumps`), or an element that appears would fade in. For the whole demo film it costs about a quarter more CPU time.
- **Skia rounds a curved or slanted edge a little differently when only a part of it is painted**, by up to 11 of 255 levels in a few pixels. `tests/compose.rs` compares exactly, so what rests there has straight sides.
- **A mask in a shape (`stencil.rs`) comes before the effects**, as the mask by a child does, so glows, outlines and shadows follow the shape. Without a feather it is a clip of the canvas and makes the layer cheaper; with one the shape is painted small, softened and read in between. In the project both are `mask`; a shape's numbers are the values of an `Effect` with its own table, which is why tracks, limits and findings work the same.
- **A mask without `h` keeps its proportions**: the shares of `w` and `h` count from different sides of the box, so equal ones would make an ellipse of a circle. `usual` of `h` is `null` for those shapes, and `boxes` tells the height that comes out.
- **An effect and a transition may share a name** (`blur`), so each is looked up only in its own table.
- **An empty `rect` paints nothing unless one of its effects draws by itself** (`effects::paints_alone`), as `confetti` does.
- **Every part of a split text keeps the shaping of its line** (`Shape::Text { part }`): kerning, gradients and outlines stay as they are in the whole text, and only the letters of the part are painted.
- **The page repeats the engine's order of parts** (`partSteps` and `delaysOf` in `loops.js`, `delays` in `project/motion.rs`), also the one of `random`. Change both together, or the lanes show other times than the film plays.
- **The page works out the pace of a speed itself** (`paceOf` in `speed.js`, as `Pace` in `project/pace.rs`), because bars are cut and get their pictures while a pointer moves. Change both together; the timeline has the engine's `pace` to compare with.
- **Only the end of a scene's last clip moves the end of the scene along** (`fitAfter` in `timeline.js`). After a speed, a typed time or another trim the page offers to shorten the scene: speeds are tried back and forth, and a length that followed them would not find its way back. It counts frames as `frame_at` in `project/compile.rs`; change both together, or scenes lose a frame.
- **Boxes on the picture have the camera of the scene in their `matrix`**, and `/api/boxes` tells it alone as `camera`: what is outermost in a scene lies in that (`outerOf` in `canvas.js`), or a drag would go too far while the camera is close.
- **What leaves a scene takes the camera moves to it along** (`forgetViews` in `camera.js`), or the server refuses because the element is still in use. Moves have no names, so the page selects them by their place and follows its own one when others come before it (`keepView`).
- **Arrow keys write when they rest** (`restKeys` in `save.js`): each press goes on from what the one before showed, and one undo takes all of them back. While a pointer drags, other keys do nothing.
- **Notes are no part of the film** (`notes.json`, own lock): they change no picture and must not cause a conflict. `app::after` renames them with scenes and elements. The brief is `script/brief` and has the film's history.
- **An agent that is open gets notes only when it asks**: nothing can write into another program's terminal. `agentframes notes --wait` ends when the person sends, which wakes an agent that ran it in the background. `agents::around` knows by the environment who opened the editor.
- **The server reads a refused request to its end** (`server::finish`); closed with unread data, the browser loses the answer.
- **`write_png` needs `accurate_rnd+full_chroma_int`**; without them ffmpeg makes stills 2 levels darker than the video.
- **Every `scale` between 4:2:0 and full colours takes `video::middle`**, also instead of a bare `format=yuv420p` or `-pix_fmt`; ffmpeg 9 would move the colours by half a pixel. One that reads a source takes `media::colours_of` instead, which also knows odd sizes and turned videos. More about versions in `docs/knowledge/ffmpeg.md`.
- **A treated sound is a file of its own** (`Tape::treated`), measured after the treatment, so the mixer and the levels need not know about it. Only rooms and what makes way for speech are made in the mixer. See `docs/knowledge/sound.md`.
- **Fades are at most half of a sound**, or the usual 0.8 s fade out would swallow short effects.
- **The server checks `Host`, `Origin` and the content type**, so that other pages in the same browser cannot read or change a film.
- **Mono narration is copied to both channels with `pan`.** FFmpeg's own mono-to-stereo step lowers it by 3 dB.
- **CSS and Skia place text differently.** Skia puts half of the letter spacing before the first glyph, and Chrome rounds the baseline; `Shape::Text` corrects both.
- **Pictures move by whole pixels** while unscaled, and large shadows are drawn small and enlarged. Both are speed choices that cannot be seen in motion.

## Limits

- In a `film.json`, a scene's `video` has to sit at an even position, unscaled relative to the film and opaque.
- Nothing converts HyperFrames HTML. The test film was transcribed by hand in 187 lines.
- The test recording is 1600x900, so in 4K it is enlarged; only text and graphics gain sharpness.
- ARM and other physical CPUs are untested.
- `quiet-bench.sh`, `bench.mjs` and the encoder `vaapi` need Linux.

## Open questions for the user

- What comes next: rebuilding the two test films as projects (tasks 12 and 13 of the plan), or a camera over the whole scene that goes to an element of the film.
- Whether to link libx264 into the process. It would skip copying about 22 GB of frames through pipes per 4K export. It needs the `libx264-dev` headers, and distributing the program would then fall under the GPL.

## Knowledge

`docs/knowledge/` holds what the code cannot show: decisions with their reasons, and gotchas. Before changing an area you don't know, search `docs/` for it. Fix a doc your change makes wrong.

Learned a decision with its reason, or a gotcha? Add it to the `docs/knowledge/` doc that owns the topic; create one only if none does, copying a sibling's shape and listing it in its parent's `## Children`. State what is, anchored to a path or symbol; no dates or session reports.
