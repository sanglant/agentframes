# Library, sound, platforms, skills and styles: plan

Status: waiting for the user's approval. Nothing of it is built.

## Intent

What the user asked for:

- A folder of their own, outside of every film: sounds and videos that must not be committed because of copyright, each with a description that says when to suggest it in the storyboard. Descriptions for the files of a film too.
- Skills for the agent, for all films or for one, so that a film can choose how the agent behaves.
- Styles to choose from in a film.
- Platforms to choose from, with the zones that their apps cover: a warning, and a view of them on hover or always.
- Control of channels, a light equalizer, and **deeper, better sound**, which matters most to the user. Dolby Atmos or better was asked about, and HDR.
- All of it on Windows as well.

## Order

| Stage | What | Needs |
|---|---|---|
| 1 | Library and descriptions | – |
| 2 | Sound: quality, equalizer, channels, depth | – |
| 3 | Platforms and their zones | – |
| 4 | Skills | 1 (the folder) |
| 5 | Styles | 1, 2 (a style holds sound settings) |
| 6 | 5.1 | 2, and a design of its own |
| 7 | HDR export | a design of its own |

Each stage is complete by itself: format, command line, MCP, editor, guide, tests. Each ends with a commit and a green run on Linux and Windows.

## Rules for every stage

- Actions go into `src/app.rs`; `main.rs`, `mcp.rs` and `server.rs` only translate. `src/project/guide.md` and `AGENTS.md` are updated in the same stage.
- A film that uses nothing new keeps its picture, by the hash of a lossless render. Its sound changes once, in stage 2, and only in precision.
- No new dependency. Filters are written in Rust, so they do not depend on how somebody's ffmpeg was built.
- A film without the library still opens. What is missing is a finding, never a crash.

### Windows

- The folder comes from `system::data_folder()`: `~/.local/share/agentframes`, on Windows `%LOCALAPPDATA%\agentframes`, beside `speech`. `AGENTFRAMES_HOME` names another one; with it, Windows and WSL can share one library. The Windows folder is hidden from most people, so the editor gets a button that opens it (`system::show`).
- `user:x` must never reach the file system: on Windows, `film\user:x` is a hidden stream inside a file called `user`. It is translated once, and a test makes sure of it.
- Each part of a library path goes through `system::is_file_name`; `..`, drives and absolute paths are refused.
- Windows ignores case in file names and Linux does not. A name whose case differs from the file is the warning `name-case`, or a film made on Windows breaks on Linux.
- Descriptions, skills and styles are read with `system::unmarked` and with either line ending. They are written to a temporary file and put in place with `system::settle` or `rename`, because virus scanners hold new files.
- Skills reach an agent as files, not as arguments: a command line there ends at 32,767 characters, and `.cmd` programs from npm take no arguments with several lines.
- Each stage passes `cargo check --tests --target x86_64-pc-windows-msvc` before the push, and the `windows-latest` job after it.

## Stage 1: library and descriptions

```
agentframes/            the data folder
  speech/               exists today
  assets/whoosh.mp3
  assets/whoosh.mp3.md
  skills/<name>/SKILL.md
  styles/<name>.json
```

**Names.** `"src": "user:whoosh.mp3"` works wherever a film has a file: tracks, clips, voices, elements, fields and fonts. The file is not copied, so it cannot be committed by mistake. On another computer `missing-file` names it and the folder in which it belongs.

**Where it is translated.** `Project::read_as` already turns `synth` into a file at the end of reading. The same place turns `user:` into an absolute path, which every `dir.join(src)` after it takes unchanged. `content.rs` does it for files that come from fields. Actions that get a `src` directly (`thumb`, `peaks`, `listen`, `look`, `transcribe`) translate in `app::source`. Answers and findings are turned back by `library::shown`, because the page finds files by the `src` that the film has.

**Descriptions.** `<file>.md` beside the file, in the library and in `assets/`. Free text, with two optional headings:

```md
Short whoosh, 0.4 s, dark.

## Use when
A card or a title flies in; a hard cut to a new topic.

## Not when
Someone is speaking. More than twice in a minute.
```

`assets` answers with both folders: `src`, `from` (`film` or `user`), `about`. Long descriptions are shortened there.

**Suggestions in the storyboard.** The guide and the request to an agent say: whenever you plan or change scenes, read the descriptions and suggest what fits. A suggestion is a note by the agent (`By::Agent` exists) with `asset: {"src", "role", "at"}`. The Script view shows it at its scene with Play, Add and Dismiss. Nothing is added to the film until the person presses Add.

| Task | Files | Tests first |
|---|---|---|
| 1.1 Folder, names, translation both ways | new `project/library.rs`, `system.rs` | `user:` in each place that takes a file; `..`, `C:`, `\`, `nul`; no path with `user:` reaches ffmpeg; names with spaces and Polish letters |
| 1.2 Translation when a film is read | `project/mod.rs`, `content.rs`, `app.rs` | The same film with a file in `assets/` and with `user:` gives the same picture and sound; a missing file is a finding; `name-case` |
| 1.3 Descriptions | `project/files.rs`, `app.rs` | BOM, CRLF, no headings, a description without a file |
| 1.4 Commands `assets`, `describe`, `import --user`, MCP, server | `main.rs`, `mcp.rs`, `server.rs` | `tests/cli.rs`, `tests/kit.rs` |
| 1.5 Suggestions | `project/notes.rs`, `agents.rs`, `guide.md` | Add writes one operation that undo takes back; a renamed scene keeps its suggestion |
| 1.6 Editor: film and library in the media panel, descriptions, suggestions, open the folder | `media.js`, `script.js`, `notes.js` | A run in the browser |

## Stage 2: deeper, better sound

Read as: fuller low end, clear voices, space and width, and no quality lost on the way. Surround is stage 6.

**What limits it now.** The mix is calculated in 32-bit floats, but finished blocks are written with 16 bits (`mixer.rs::bytes`), and the export encodes AAC at 192 kbit/s (`video.rs`). There is no equalizer, compressor or room for files, and `pan` exists only inside `synth`.

**Quality, for every film.** Blocks with 24 bits, and AAC at 320 kbit/s. `RECIPE` goes up, so each film is mixed again once. The cache of finished sound grows by half, and a WAV header then reaches its limit at about 4 hours instead of 6; a longer film needs RF64 or stays at 16 bits. That is decided in task 2.1 by what browsers play.

**Treatment**, for tracks, voices, the sound of clips, and the master:

```json
{ "id": "music", "src": "user:theme.wav", "role": "music",
  "tone": { "low": 3, "mid": -2, "high": 1, "low_cut": 30 },
  "pan": -0.2, "channels": "stereo", "width": 1.2,
  "press": 0.3, "room": { "size": 0.4, "amount": 0.15 } }
```

| Property | Meaning |
|---|---|
| `tone` | dB for low (shelf at 110 Hz), mid (bell at 1 kHz) and high (shelf at 8 kHz), -12 to 12; `low_cut` in Hz. Or a name: `clear-voice`, `warm`, `deep`, `bright`, `phone` |
| `pan`, `width` | -1 to 1; 0 is mono, 1 as recorded, up to 2. Below 120 Hz the sound stays in the middle, or phones lose the bass |
| `channels` | `stereo`, `left`, `right`, `swap`, `mono`: for a microphone on one side only |
| `press` | 0 to 1: evens out loud and quiet |
| `room` | Reverb, for depth |
| `under_tone` | Music makes room for speech only where speech lies (1 to 4 kHz), so it keeps its bass and has to go down less |

`master` takes `tone` and `press` too. New films start with `clear-voice` on speech and `under_tone` on music; films that exist stay as they are until somebody chooses it.

**How.** A new `project/tone.rs` works on the samples that `Tape::read` gives. Loudness is measured after the treatment, or more bass would only make a track quieter. The treatment is a part of a block's name, so only blocks with a changed track are mixed again. Filters settle in the second before a block (`LEAD`); with a `room`, `LEAD` grows to the length of its tail.

| Task | Files | Tests first |
|---|---|---|
| 2.1 24 bits, 320 kbit/s | `mixer.rs`, `video.rs`, `server.rs` | Size and header of the WAV; Chromium plays it; noise floor below that of 16 bits |
| 2.2 `channels`, `pan`, `width` | `tone.rs`, `format.rs`, `mixer.rs` | A tone on one side; `mono` and `swap` exactly; no level lost by mono files |
| 2.3 `tone` and its names | `tone.rs` | Gain at 50 Hz, 1 kHz and 10 kHz within 0.5 dB; two blocks join without a step; 0 dB changes no sample |
| 2.4 `press`, `under_tone`, `room` | `tone.rs`, `sound.rs` | Less range at the same loudness; the bass stays under speech; a tail goes over the end of a block |
| 2.5 Master, rough mix, `check` | `mixer.rs`, `review.rs` | The film still meets `lufs` and `peak`; the rough mix has the same treatment |
| 2.6 Commands, MCP, guide, editor with sliders, and a switch to hear it without | `app.rs`, `panel.js`, `props.js` | `tests/sound.rs`, a run in the browser |

Tests cannot say whether it sounds good. Before 2.6 ends, the user gets the same film before and after at the same loudness, and the names of `tone` are tuned by what they hear.

**Not built: Dolby Atmos.** ffmpeg cannot encode it; it needs Dolby's own tools. The open alternative, IAMF (Eclipsa Audio), is in ffmpeg since 7.0 and can be looked at with stage 6.

## Stage 3: platforms

`formats` get `platforms`: `{ "name": "tall", "w": 1080, "h": 1920, "platforms": ["tiktok", "reels", "shorts"] }`. A new `src/platform.rs` is one table like `effects/`: name, size, zones in shares of the picture, source, and date of the source.

First values, for 1080x1920, in pixels:

| Platform | Top | Bottom | Left | Right | More |
|---|---|---|---|---|---|
| TikTok | 240 | 660 | 120 | 120 | A wider column of buttons on the right, from y 840 |
| Instagram Reels | 269 (14%) | 672 (35%) | 65 (6%) | 65 (6%) | |
| YouTube Shorts | 288 | 672 | 48 | 192 | |

**These are not confirmed.** They come from third-party pages that name the platforms' guides for advertisements as their source; pages disagree about TikTok's right side. The official pages could not be opened from here. Advertisements have larger zones than ordinary posts, so the table gets both (`ad`, `post`) if the sources give both. Nothing is released before the values are checked against `www.facebook.com`, `support.google.com` and `ads.tiktok.com`.

- **Warning `under-interface`**, for each platform by name: lines of text, captions, and pictures or graphics that fill less than half of the picture. Backgrounds and clips do not count. Judged at rest, as `off-picture` is, with the elements of the film and captions included.
- **Editor:** a button for each platform above the picture. Hovering it shows the zones, a click keeps them on, also while the film plays. They also appear while an element is dragged into one. They are a layer of the page and never part of a render.
- **Export:** choosing a platform picks the output with its format, or offers to add one through `add-format --platform tiktok`.

| Task | Files | Tests first |
|---|---|---|
| 3.1 Check the sources, write the table | `platform.rs` | Zones lie inside the picture and leave a middle |
| 3.2 Format and check | `format.rs`, `review.rs`, `grow.rs` | A caption at the bottom of a tall film warns; a background does not; a wide film never does |
| 3.3 Commands, MCP, guide | `app.rs`, `main.rs`, `mcp.rs` | `tests/check.rs`, `tests/cli.rs` |
| 3.4 Editor: zones, warning, export | new `zones.js`, `canvas.js`, `page.js`, `export.js` | A run in the browser, at rest and while it plays |

## Stage 4: skills

- A skill is a folder with `SKILL.md` (`name`, `description`, text), as Claude Code has them, in the library or in `<film>/skills/`. With the same name, that of the film counts.
- `"agent": { "skills": ["yt"] }` in `script.json` turns skills on, with history and undo.
- Before an agent starts, the chosen skills are copied with all their files to `<film>/.agentframes/agent/skills/`. The request names them and says to read them first. So all three programs can read them from inside their sandbox. An agent that is already open gets the same through `notes`, and there is an MCP tool `skills`.
- The editor lists skills with their description and origin. A skill in a film that somebody else made is an instruction to an agent that may run commands, so the editor shows its text, and it works only after the person has allowed it once on this computer. Changed text asks again.

| Task | Files | Tests first |
|---|---|---|
| 4.1 Find, read, choose | new `project/skills.rs`, `format.rs` | The film's wins; broken front matter is a finding; CRLF |
| 4.2 Hand over | `agents.rs`, `app.rs` | Each stand-in program gets the path; 40 KB of skill on Windows; not allowed means not handed over |
| 4.3 Commands, MCP, guide, editor | `main.rs`, `mcp.rs`, `notes.js` | `tests/agents.rs`, a run in the browser |

The first skill is the user's own `yt`. Its text is needed for a real run, not for the code.

## Stage 5: styles

A style is a JSON file with a part of a film's look and sound: `about`, `tokens` (colours, fonts, text), `presets`, `rules`, `look`, `master`, and `tone` for speech and music.

- `style save <film> <name>` makes one from a film; `style apply <film> <name>` writes it into a film as one change that undo takes back.
- Applying copies. The film stays whole without the library, and a style that changes later does not change old films. Names that both have are replaced, others stay, nothing is deleted. Fonts are copied into `assets/`; a font that is only licensed to the user stays a `user:` path if the style says so.
- The editor shows styles as small pictures of the present scene, drawn through `/api/draft`.

| Task | Files | Tests first |
|---|---|---|
| 5.1 Save and apply | new `project/styles.rs`, `app.rs` | Save, apply to the starter film, undo: the same revision; an unknown key is a finding |
| 5.2 Commands, MCP, guide, editor | `main.rs`, `mcp.rs`, `gallery.js` | `tests/edit.rs`, a run in the browser |

## Later, each with its own design

- **5.1 (stage 6).** `Stereo` is the shape of every sound in `sound.rs`, `mixer.rs`, `level.rs` and `stretch.rs`. To clear first: which platforms keep more than two channels.
- **HDR export (stage 7).** MP4 can hold it, with HEVC or AV1 and 10 bits. Nothing makes it by itself: everything is drawn with 8 bits in BT.709, and HDR clips are turned into SDR when they are read. It needs 10 bits in `frame.rs`, `draw.rs` and `video.rs`, other encoders, and a rule for how bright white text is. The 12 s target stays for SDR only.

## Risks

| Risk | Answer |
|---|---|
| A `src` that is not translated in one of about 30 places | One translation when the film is read, and a test that searches everything given to ffmpeg for `user:` |
| Absolute paths of this computer end up in `script.json` or `film.json` | Only `typed` has them; a test looks through the saved files |
| Treatment makes long films slow to mix | Measured on a film of an hour before and after 2.4; the filters use `#[multiversion]` |
| Zones change with each version of an app | One table with the date and source of each entry |
