# Library, sound, platforms, styles and skills: plan

Status: approved by the user. Stages 1 to 5 are built; 5.1 and HDR need designs of their own. The first version was reviewed against the code; what that changed is at the end.

Built otherwise than planned: `treat` is one object in place of single keys; `tone` has `presence` and `body`, because bass alone cannot be heard on a phone; the zones come from public sources and Google's own diagram, with entries of their own for posts and advertisements; and what lies in a film's folder is kept from agents until it is allowed.

## Intent

What the user asked for:

- A folder of their own, outside of every film: sounds and videos that must not be committed because of copyright, each with a description that says when to suggest it in the storyboard. Descriptions for the files of a film too.
- **Deeper, better sound**, which matters most to the user: control of channels, a light equalizer. Dolby Atmos or better was asked about, and HDR.
- Platforms to choose from, with the zones that their apps cover: a warning, and a view of them on hover or always.
- Styles to choose from in a film.
- Skills for the agent, for all films or for one, so that a film can choose how the agent behaves.
- All of it on Windows as well.

## Order

| Stage | What | Needs |
|---|---|---|
| 1 | Library and descriptions | – |
| 2 | Sound: equalizer, channels, depth, even effects | – |
| 3 | Platforms and their zones | – |
| 4 | Styles | 1, 2 (a style holds sound settings) |
| 5 | Skills | 1 (the folder); nothing else waits for it |
| later | 5.1, then HDR export | a design each |

Each stage is complete by itself: format, command line, MCP, editor, guide, tests. Each ends with a commit and a green run on Linux and Windows.

## Rules for every stage

- Actions go into `src/app.rs`; `main.rs`, `mcp.rs` and `server.rs` only translate. `src/project/guide.md` and `AGENTS.md` are updated in the same stage.
- A film that uses nothing new keeps its picture (hash of a lossless render) and the samples of its mix. Only the bitrate of the exported sound changes.
- No new dependency. Filters are written in Rust, so they do not depend on how somebody's ffmpeg was built.
- New types are entered in `format::keys`. Each new key becomes a reserved word for languages, cuts and formats, so likely names of variants are avoided (`compress`, not `press`), and the guide names the new words.

### Windows

- The library lies in `system::data_folder()/agentframes`, beside `speech`: `~/.local/share/agentframes`, on Windows `%LOCALAPPDATA%\agentframes`. `AGENTFRAMES_HOME` names another one; with it, Windows and WSL can share one library. Windows hides its folder from most people, so the editor gets a button that opens it (`system::show`).
- `user:x` must never become a file name: on Windows, `film\user:x` is a hidden stream inside a file called `user`. After every action, no file in a film's folder may have `:` in its name, and nothing given to ffmpeg may begin with `user:`. Both are tests on `windows-latest`.
- Each part of a library path is checked by the rule of Windows on both systems (`system::is_name_in_windows`, made public), split at `/` only, and never empty. `system::is_file_name` allows everything on Linux, so it is not enough. A file in the library with a name that Windows refuses is listed with the reason.
- `name-case`: a name that opens although its case differs from the file is a warning, or the film breaks on Linux. On Linux, `missing-file` names a file that differs only in case.
- Texts are read with `system::unmarked` and either line ending, and written through `media::save`, which renames and tries again. Never `settle`, which keeps the old file if that is held.
- Skills reach an agent as files or over MCP, not as arguments: a command line on Windows ends at 32,767 characters.
- `cargo check --tests --target x86_64-pc-windows-msvc` before each push, the `windows-latest` job after it.

## Stage 1: library and descriptions

```
agentframes/
  speech/               exists today
  assets/whoosh.mp3
  assets/whoosh.mp3.md
  styles/<name>.json
  skills/<name>/SKILL.md
```

**Names.** `"src": "user:whoosh.mp3"` works wherever a film has a file. The file is not copied, so it cannot be committed by mistake. On another computer `missing-file` names it and the folder in which it belongs. For a track with role `effect` that is a warning and the effect stays silent; for everything else it is an error.

**Translation into paths.** One function, `library::path(dir, text)`, is called in these places:

| Place | For |
|---|---|
| `Project::read_as` | Tracks, clips, `voice.src`, `voice.timings`, fonts |
| `Builder::build` in `content.rs`, after states, `overrides` and fields | Elements. `overrides` and `states` stay raw JSON until there, so `read_as` cannot reach them |
| `ready::named` | So that a library file that was replaced is noticed |
| `app::source`, `app::font` | Actions that get a name directly |
| `files::keep_timings` | Word times get a name without `user:` |

`read_as` checks only the form of a name, never whether the file is there, because its answer is kept by revision.

**Translation back.** Answers that carry a `src`, findings and error texts pass `library::shown`, in both spellings of Windows. `app::folders` and the paths of written files do not. The page finds files by comparing `src`, so a missed place costs it lengths and waveforms.

**Protection.** One function refuses to write an export, a frame or a sheet into the library's `assets`, because other films use those files.

**Descriptions.** `<file>.md` beside the file, in the library and in `assets/`. Everything is optional:

```md
---
role: effect
hit: 0.085
most: 1
---
Short whoosh, dark.

## Use when
A card or a title flies in; a hard cut to a new topic.

## Not when
Someone is speaking.
```

`hit` is the second that should lie on the cut, `most` how often a film may have it (`sound-too-often`). `listen` also answers the loudest moment, so that nobody has to measure it. `assets` answers with both folders: `src`, `from` (`film` or `user`), `about`; it shortens the free text, never the two lists. A description without its file is listed as missing, so a folder of descriptions can be shared as a shopping list.

**Suggestions in the storyboard.** An own list `suggestions` in `notes.json`, each with `id`, `src`, `role`, `text` (the reason) and a place. They follow renames as notes do. Two actions: `suggest` and `settle_suggestion`. The Script view shows them at their scene with Play, Add and Dismiss. Add writes one edit, with the `hit` on the cut and no fade in. It counts as added while the element it made is in the film, so undo needs nothing. Dismissed ones stay, so that the agent does not suggest them again.

The guide and the request say when: whenever scenes are planned or changed, read the descriptions. In a film that is the person's work the agent suggests. When it was asked for a whole draft, it puts everything in and names its own ideas in a note for each scene.

**Agents.** An agent's sandbox may forbid to write outside of the film, so the library is changed only through the MCP tools, and the request says so. `AGENTFRAMES_HOME` is passed on to the MCP server of all three programs; Codex hands over only a fixed list of variables.

| Task | Files | Tests first |
|---|---|---|
| 1.1 Folder, names, both translations | new `project/library.rs`, `system.rs` | `..`, `C:`, `\`, `nul`, an empty part, on both systems; spaces and Polish letters |
| 1.2 Translation in all places above, protection | `project/mod.rs`, `content.rs`, `ready.rs`, `files.rs`, `app.rs`, `review.rs` | The same picture through `src`, a field, a row, `overrides`, `states`; a replaced file is noticed; no answer holds the library's folder; an export into the library is refused |
| 1.3 Descriptions, `hit`, `most` | `project/files.rs`, `listen.rs`, `review.rs` | BOM, CRLF, broken front matter, a description without a file |
| 1.4 Suggestions | `project/notes.rs`, `agents.rs`, `guide.md` | Add, undo, dismiss, a renamed scene |
| 1.5 Commands `assets`, `describe`, `import --user`, MCP, server, variable for agents | `main.rs`, `mcp.rs`, `server.rs`, `agents.rs` | `tests/cli.rs`, `tests/kit.rs`, `tests/agents.rs` |
| 1.6 Editor: film and library, descriptions, suggestions, open the folder; read the files again on focus | `base.js`, `media.js`, `script.js`, `notes.js` | A run in the browser |

## Stage 2: deeper, better sound

Read as: fuller low end, clear voices, space and width. Surround comes later.

**What limits it now.** There is no equalizer, compressor or room for files, and `pan` exists only inside `synth`. The one lossy step is AAC at 192 kbit/s. Effects get a fade in of 0.08 s unless told otherwise, which takes the attack off a pop.

**Bitrate, for every film:** AAC at 320 kbit/s, one value in `video.rs`. Measured with ffmpeg 6.1.1: the error of AAC falls from -60 to -67 dB. 16 bits in the mix cause -96 dB, so blocks with 24 bits would bring nothing and are not built.

**Treatment**, for tracks, voices and the sound of clips:

```json
{ "id": "music", "src": "user:theme.wav", "role": "music",
  "tone": { "low": 3, "mid": -2, "high": 1, "low_cut": 30 },
  "pan": -0.2, "channels": "stereo", "width": 1.2,
  "compress": 0.3, "room": { "size": 0.4, "amount": 0.15 } }
```

| Property | Meaning |
|---|---|
| `tone` | dB for low (shelf at 110 Hz), mid (bell at 1 kHz) and high (shelf at 8 kHz), -12 to 12; `low_cut` in Hz. Or a name: `clear-voice`, `warm`, `deep`, `bright`, `phone` |
| `pan`, `width` | -1 to 1; 0 is mono, 1 as recorded, up to 2. Below 120 Hz the sound stays in the middle, or phones lose the bass |
| `channels` | `stereo`, `left`, `right`, `swap`, `mono`: for a microphone on one side only |
| `compress` | 0 to 1: evens out loud and quiet |
| `room` | Reverb, for depth |
| `level` | `even`, for effects: the loudest 50 ms lie 5 dB below speech, however loud the file is |
| `until` | Where a track ends, of the same type as `at`, also with `loop`: music that stops before a punchline |

For the film:

```json
"sound": { "speech": { "tone": "clear-voice", "compress": 0.3 }, "music": { "under_tone": -9 } },
"master": { "lufs": -14, "peak": -1, "tone": "warm", "compress": 0.2 }
```

`sound` is the default for speech and for music; a value on the item wins, `null` turns it off. `under_tone` lowers only the band of speech (1 to 4 kHz) while someone speaks, so the music keeps its bass and `under` can be smaller. New films start with these values; without the key a film sounds as it did.

**How.**

1. `channels`, `tone`, `pan`, `width` and `compress` are one pass over the part of the file that plays. The result is a file in the cache, named by its content and the treatment, as sounds at another speed are today. The mixer, the scan, the levels and the names of blocks then work on that file unchanged. The pass streams, begins a second earlier in the file so that filters have settled, and `compress` counts its threshold from the loudness after `tone`. Where a loop begins and ends is still taken from the untreated file.
2. `room` and `under_tone` are made in `Mixer::sum`, because they follow fades and ducking. A line with `room` has its tail (3 s at most) as its run-up and after its end, and blocks that hear only the tail read it too.
3. The treatment of the master is the last step of `Mixer::sum`, before anything is measured, or the film would miss its `lufs`.
4. The editor plays a changed slider before it is saved: `sound_now` takes operations, as `/api/draft` does. "Without" is a draft without the treatment, at the same loudness, because the louder one always seems better.

| Task | Files | Tests first |
|---|---|---|
| 2.1 320 kbit/s; the guide's example of an effect without a fade in | `video.rs`, `guide.md` | Bitrate of the file; the samples of the mix are the same |
| 2.2 The pass and its file; `channels`, `pan`, `width`, `tone` | new `project/tone.rs`, `format.rs`, `sound.rs` | Gain at 50 Hz, 1 kHz and 10 kHz within 0.5 dB; +12 dB low at the same LUFS; a clip over two scenes without a step; the same loop points; mono files lose no level |
| 2.3 `compress`, `level: even`, `until` | `tone.rs`, `sound.rs` | Less range at the same loudness; two pops of different files equally loud; `until` moves with its scene |
| 2.4 `room`, `under_tone`, master | `mixer.rs` | A tail goes over the end of a block; the bass stays under speech; `lufs` and `peak` are met |
| 2.5 Defaults in `sound`, drafts, the finished loudness in `check` | `format.rs`, `app.rs`, `review.rs` | A film without the key has the same samples; the rough mix has the treatment |
| 2.6 Commands, MCP, guide, sliders | `mcp.rs`, `server.rs`, `panel.js`, `props.js`, `player.js` | `tests/sound.rs`, a run in the browser |

Before 2.6 ends, a film of an hour is measured: the first mix, and one slider. The mix of all blocks is finished again when the gain of the film moves, as with every change of a level today; Play takes the rough mix meanwhile.

Tests cannot say whether it sounds good. The user gets the same film before and after at the same loudness, and the named values are tuned by what they hear.

**Not built: Dolby Atmos.** ffmpeg cannot encode it; it needs Dolby's own tools. The open alternative, IAMF (Eclipsa Audio), is in ffmpeg since 7.0 and can be looked at with 5.1.

## Stage 3: platforms

`formats` get `platforms`: `{ "name": "tall", "w": 1080, "h": 1920, "platforms": ["tiktok", "reels", "shorts"] }`. A new `src/platform.rs` is one table like `effects/`: name, size, rectangles in shares of the picture with what covers them (`header`, `caption`, `buttons`), source, and date of the source. A format with another shape than its platform gets the warning `platform-shape`, and its zones are neither checked nor shown.

First values, for 1080x1920, in pixels:

| Platform | Top | Bottom | Left | Right | More |
|---|---|---|---|---|---|
| TikTok | 240 | 660 | 120 | 120 | A wider column of buttons on the right, from y 840 |
| Instagram Reels | 269 (14%) | 672 (35%) | 65 (6%) | 65 (6%) | |
| YouTube Shorts | 288 | 672 | 48 | 192 | |

**These are not confirmed.** They come from third-party pages that name the platforms' guides for advertisements as their source; pages disagree about TikTok's right side. Ordinary posts have smaller zones: a kit for reels that a colleague of the user works with leaves 480 at the bottom and 192 at the right below the titles. So the table gets `ad` and `post`. Nothing is released before the values are checked against `www.facebook.com`, `support.google.com` and `ads.tiktok.com`, which cannot be opened from here.

- **Warning `under-interface`**, a check of its own over the elements of scenes and of the film, where the editor puts captions; `off-picture` does not look there. It judges text, captions, and pictures or graphics that fill less than half of the picture, each in the middle of the time in which it shows, with groups, motion and camera, by the code of `placed_at`. Pinned elements and videos are left out. One finding for each element, however many lines, platforms and outputs it concerns.
- **What AgentFrames makes itself must not warn.** `add-format --platform tiktok` puts small things into the free area and not into the whole picture, and the button for captions takes the lower edge of that area. Today both end up under the interface.
- **Editor:** a button for each platform above the picture. Hovering it shows the zones, a click keeps them on, also while the film plays. They also appear while an element is dragged into one. They are a layer of the page (`#zones`, below `#marks`, which is empty during play), never part of a render.
- **Export:** choosing a platform picks the output with its format, or offers to add one.

| Task | Files | Tests first |
|---|---|---|
| 3.1 Check the sources, write the table | `platform.rs` | Zones lie inside the picture and leave a middle |
| 3.2 Format, checks | `format.rs`, `review.rs`, `app.rs` | 50 lines of captions in the film give one warning; what only comes through a zone gives none; a background gives none; 2160x3840 and 720x1280 |
| 3.3 `add-format --platform`, MCP, guide with a vertical example | `grow.rs`, `layout.rs`, `main.rs`, `mcp.rs` | The guide's film turned to vertical has no `under-interface` |
| 3.4 Editor | new `zones.js`, `index.html`, `style.css`, `server.rs`, `canvas.js`, `page.js`, `export.js` | A run in the browser, at rest and while it plays |

## Stage 4: styles

A style is a JSON file with a part of a film's look and sound: `about`, `tokens` (colours, fonts, text), `presets`, `rules`, `look`, `sound`, `master`.

- `style save <film> <name> --output NAME` resolves every choice between variants for that output, because another film has other languages and formats. Fonts are copied into the library, so a style never names a file of a film.
- `style apply <film> <name>` imports the fonts and writes everything else as one change that undo takes back. It copies: the film stays whole without the library, and a style that changes later does not change old films. Names that both have are replaced, others stay, nothing is deleted. After an undo the fonts stay in `assets/`.
- The editor shows styles as small pictures of the present scene, drawn through `/api/draft`.

| Task | Files | Tests first |
|---|---|---|
| 4.1 Save and apply | new `project/styles.rs`, `app.rs` | Save in film A, delete A, apply to the starter film, render; undo gives the same revision; a film with two languages and formats |
| 4.2 Commands, MCP, guide, editor | `main.rs`, `mcp.rs`, `gallery.js` | `tests/edit.rs`, a run in the browser |

## Stage 5: skills

AgentFrames ships no skill. People put their own into the library or into a film.

- A skill is a folder with `SKILL.md` (`name`, `description`, text) and any other files. With the same name, that of the film counts. `"agent": { "skills": ["yt"] }` in `script.json` turns skills on.
- An MCP tool `skills` answers with the text and each file; this works in every sandbox. The request names the chosen skills, and the copies in `.agentframes/agent/skills/<name>-<hash>/` as the second way. The person's message and the rules of the request come before a skill.
- A skill that lies in a film may come from somebody else and is an instruction to an agent that may run commands. The person allows it once on this computer, for all its files by their hash; changed files ask again. Only the editor can allow. This protects from instructions that nobody has seen, not from a hostile agent. Skills in the person's own library need no permission.
- The same danger exists today without this feature: Claude Code reads `.claude/` and `CLAUDE.md` in a film's folder by itself when the editor starts it. Task 5.1 finds out what it takes over there and shows it, or keeps it out.
- A started agent cannot ask while it works. The request tells it to leave questions and long texts as notes and to end; the answer goes on in the same conversation.

| Task | Files | Tests first |
|---|---|---|
| 5.1 Find, read, choose, allow | new `project/skills.rs`, `format.rs`, `files.rs` | The film's wins; a changed second file asks again; broken front matter; files of a skill are not listed as assets |
| 5.2 Hand over | `agents.rs`, `app.rs`, `mcp.rs` | Stand-ins; 60 KB of skill on Windows; then by hand one run with each real program |
| 5.3 Commands, guide, editor | `main.rs`, `notes.js` | `tests/agents.rs`, a run in the browser |

**`ig-buddy`** (a colleague's skill that the user showed) is not taken in. It adds no function, depends on `CLAUDE.md`, `frame.md` and Python tools made for HyperFrames, is written for one person's travel reels, and its repository has no licence. It served as a test of this plan: `hit`, `most`, `level: even` and `until` come from comparing it with what AgentFrames can do.

## Later, each with its own design

- **5.1.** `Stereo` is the shape of every sound in `sound.rs`, `mixer.rs`, `level.rs` and `stretch.rs`. To clear first: which platforms keep more than two channels.
- **HDR export.** MP4 can hold it, with HEVC or AV1 and 10 bits. Nothing makes it by itself: everything is drawn with 8 bits in BT.709, and HDR clips are turned into SDR when they are read. It needs 10 bits in `frame.rs`, `draw.rs` and `video.rs`, other encoders, and a rule for how bright white text is. The 12 s target stays for SDR only.

## Found on the way, not part of this plan

By reading the code, none of it run. The user decides whether any of it comes in.

| Gap | For |
|---|---|
| Captions with the spoken word in a coloured box, and at most so many words in a line | Reels |
| Captions for what is said in clips; they exist only for `voice`, so cutting pauses with `tighten` gives none | Reels recorded on camera |
| `fit`: a picture or a wide clip whole, or filling its box; pictures are stretched today | 16:9 clips in vertical films |
| A still of a clip (freeze frame); emoji inside a line of text | Reels |
| A warning when something covers a face | Would fit beside `under-interface` |
| `transcribe --scene` may give words the wrong times if the voice uses only a part of its file | A fault, small |

## Risks

| Risk | Answer |
|---|---|
| A place that takes a file without translating it | The two tests under Windows, and one that compares all ways to name a file |
| Treatment makes long films slow to mix | The pass is made once for each file and setting; an hour is measured in stage 2 |
| Zones change with each version of an app | One table with the date and source of each entry |
| The sound is a matter of taste | The user listens before the named values are fixed |

## What the review changed

- 24-bit blocks are gone: they bring nothing and would have cut the longest film from 6 hours to 4.
- Treatment is a file made once, not a step on each block, where it would have missed the loudness, the ends of blocks and cuts between scenes.
- `user:` is translated in five places, not one: `overrides`, `states` and the memory of the editor would have been missed.
- Suggestions have their own list: as notes they would have looked like questions, and could not be accepted.
- The check of zones also sees the elements of the film. Otherwise it would have missed all captions made in the editor.
- Skills are last, and only the person can allow one that came with a film.
