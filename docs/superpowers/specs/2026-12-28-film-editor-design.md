# Film editor for people and agents: design

Status: approved by the user. Nothing is built yet.

## Intent

AgentFrames exports fast, but a film is a 100 KB `film.json` of raw pixels that only a hand-written exporter can produce. The user wants an interactive editor in which they and an AI agent work on the same film: the agent fetches the data and edits the film over MCP or the CLI, the user sees it and corrects anything by hand.

## What the user decided

- An interactive editor with everything editable by hand: scenario, animations, colours and template styles.
- Agents reach the same data through MCP and the CLI.
- Local only. No accounts, hosting or remote access.
- Films come from different projects and brands, not only the AccuRanker demos.
- Several clips at once from the first version, including transparent ones (an animated character over a recording).
- One film has variants of content (such as `play` and `social`) and of format (horizontal and vertical).
- Scene transitions from the first version: crossfade, slide, wipe.
- The friend (author of `youtube-film-kit`) has agreed to reuse of his code. The repository has no licence file yet.

Everything else below is a proposal, marked **[call]** where a different choice was realistic.

## Goals

1. A film is a small, readable project that an agent can write from scratch and a person can edit without code.
2. Whatever the editor can change, MCP and the CLI can change, and the other way round.
3. A change by one side shows up on the other within a second or two and never silently overwrites it.
4. What the preview shows is what the export contains: one renderer.
5. The current export speed is kept.

## Non-goals

- Remote or multi-user use.
- A converter from HyperFrames or Remotion.
- Face detection, transcription of raw footage, beat snapping, vlog stickers.
- Generating voice from the editor. Changing a narration text marks its voice file as outdated; the agent or the user makes the new file as today. **[call]**
- Arbitrary code inside a template. What the format cannot express enters as a ready video or image. **[call]**

## Would be a failure even if it works

- The editor becomes the only comfortable way to work and agents fall back to editing files blind.
- A second renderer in the browser that drifts from the export.
- Every new brand needs changes in the engine.

## Approaches

| Approach | Trade-off |
|---|---|
| Scenario as data, look as code | The most freedom for agents. A graphical editor cannot reliably write changes back into code, so it fails the "edit animations and styles by hand" decision. This was the earlier recommendation; the full editor rules it out. |
| Scenario only, look built into the engine (as in `youtube-film-kit`) | The simplest format. Every new visual idea needs a change of the tool, and the user's films differ too much. |
| **Scenario and template both as data** (chosen) | Everything is editable by both sides and can be checked before rendering. The cost: the format has to be rich enough, and exotic effects come in as ready clips. |

## Project on disk

```
my-film/
  script.json      what the film says: scenes, texts, clips, sound
  template.json    how it looks: colours, text styles, scene layouts, animations
  notes.json       remarks for the agent, tied to a scene or an element
  assets/          clips, pictures, fonts, voice, music
  .agentframes/    history, cache, compiled film.json (git-ignored)
```

Plain files in git are the only truth. `film.json` stays the engine's input and becomes build output; hand-made `film.json` files still render.

### script.json

- Film: fps, languages, cuts, formats, outputs, audio tracks, default voice lead and tail (0.5 s and 0.7 s).
- Scene: `id`, `layout`, `length`, `fields`, `clips`, `voice`, `cues`, `elements`, `overrides`, `transition`, `only`.
- **Variants** are described in their own section below.
- `length` is seconds, or `"voice"`: lead + voice + tail, with `lead` and `tail` replaceable per scene. It is resolved for each output and rounded up to whole frames, so a longer scene does not make the later ones render again.
- `fields` fill the layout's named slots with texts or pictures.
- `clips`: source, in point, out point and slot. Clips may follow each other in one slot while the graphics carry on, and clips in different slots play at the same time. A file with transparency keeps it.
- `voice`: audio file, optional word timings (ElevenLabs alignment is read directly) and the text it was made from, so an outdated voice is detected. Optional hand-corrected caption lines, also marked when the voice changes.
- `cues`: names for moments of this scene, each a spoken phrase per language (first occurrence unless numbered) or a number of seconds.
- `elements`: extra elements only this scene has, with their place in the stack.
- `overrides`: changes to single elements in this scene only, by element id and property, including motion and visibility.
- `transition`: how this scene replaces the one before it: `cut` (default), `crossfade`, `slide` or `wipe`, with a direction, a length and an ease.

### template.json

- `tokens`: colours, fonts (with a weight for variable fonts) and text styles, referred to by name.
- `layouts`: trees of elements. Each has a stable `id`, a kind (the engine's shapes plus `clip`, `captions`, `repeat`), a box, a style and `motion`. Any element may have a shadow. Fills may be linear gradients; rectangles may have an outline.
- Boxes are relative to the parent's box. A width or height is a number, `hug` (as large as the content) or `fill` (the rest of the parent's box; in a row or column the leftover, shared equally). Rotation and scale turn around the element's centre unless an origin is given.
- Text has alignment, wrapping and a maximum number of lines. Its content may mix fields and fixed text in several colours.
- A group can lay out its children in a row or column with a gap, alignment and padding, and can be as large as its content. This covers caption pills, labels with rules and centred lockups. There are no formulas. **[call]**
- `repeat` goes over a list field or over the film's scenes (filtered by layout), shares the box evenly and has separate states for items before, at and after the current scene.
- `captions` splits speech as `build-timeline.mjs` in `grank-videos` does (sentence, comma, then a space near the middle), with a maximum length per line, 44 characters by default.
- `motion` is a list. Each entry is a preset with parameters, or keyframes per property with an ease. Two keyframes at the same time are a jump. Motion of x and y is an offset from the element's box.
- Times are anchored to scene start, scene end, a clip's start or a cue, plus an offset; a duration may run "to scene end". The template names cues and each scene says which words they are, because the words differ per scene and language.
- A `clip` is an element like any other in the stack: graphics may lie below, between and above clips. It may move (by whole pixels), fade, be cut by its parent and have rounded corners. Its scale is baked in during preparation; it does not rotate. **[call]**
- `formats`: per layout, the formats it has been arranged for. Any value in the template may differ per format in the same way as script values do (see Variants).

```json
{ "id": "filter", "layout": "chapter", "length": "voice",
  "fields": { "label": { "en": "Filter", "pl": "Filtry" } },
  "voice": { "en": { "src": "assets/vo/filter.json" } },
  "cues": { "open": { "en": "Add a filter" } },
  "clips": [{ "slot": "screen", "src": "assets/screen.mp4", "in": 19.7 }],
  "overrides": { "logo": { "x": 180 } } }
```

A template is copied into the film, so old films rebuild the same way later. **[call]**

### Variants

A film has up to three dimensions: language (`en`, `pl`), cut (`play`, `social`) and format (`wide` 1920x1080, `tall` 1080x1920). Names are unique across all three.

- Texts, paths, in and out points, voice, cues, lengths and music take one value or a value per name: `{"en": "Get it", "pl": "Pobierz", "pl+social": "Pobierz za darmo"}`. The entry that names the most dimensions wins; `*` is the rest. Two equally specific matches are an error. Maps whose keys the author names (fields, cues, tokens, presets, layouts, overrides) are never a choice themselves; their values can be. An override without a value for the current output does not apply there.
- `only` limits a scene to some variants, so a cut may have other scenes.
- Overrides are shared by languages and cuts but belong to one format, because a position in a horizontal picture means nothing in a vertical one. Colour and text style overrides apply to every format.
- A clip has a focus point per format, which decides what is cropped.
- `outputs` lists the films to export, such as `social-pl-tall`. Nothing else is rendered or checked. A layout without the needed format is an error, and the editor offers a first arrangement to correct by hand.

## Parts

```
 editor (browser) ── HTTP + events ── agentframes serve ─┐
 agent ── agentframes mcp (stdio) ───────────────────────┼─ project library ── files
 agent / CI ── agentframes get|edit|check|frame|render ──┘   (operations, checks, compiler, renderer)
```

All of it is one Rust binary, with the editor's built files embedded. The three doors use one library and hold no logic of their own.

**Operations.** A change is a list of small operations, such as set a field, move a scene, add an element or set a keyframe. It is applied whole or not at all, under a file lock.

- A revision is the content hash of both files. Every change first re-reads them, so an edit made outside the tool is noticed even when no server runs.
- Conflicts are judged per property (per item id in lists). A list based on an older revision goes through unless a property it touches has changed since; then the answer carries the current values. The editor keeps the user's value on screen as unsaved and offers "use mine" or "use theirs".
- A change is refused only when the result could not be loaded: wrong type, unknown field, duplicate id, reference to something that does not exist. Other errors are saved, shown at the element with a placeholder in the picture, and block only the export.
- Renaming updates every reference. Deleting something still in use is refused with the list of uses. After a change of layout, fields and overrides that no longer fit stay in the file and are reported.
- A write goes through a journal, so a crash leaves either the old or the new version of both files.

**History.** Every change is recorded with its author (editor, agent, outside), the full content of both files and its inverse. One gesture is one step, and so is typing in one field. Ctrl+Z undoes only changes made in the editor; changes by the agent or from outside are undone from the history panel, where they are listed. Undo is possible while the values are still the ones that change wrote, and is itself a new entry.

**Direct file edits** by an agent or git are allowed but not advised; `schema` tells agents to use `edit`. The server waits until both files are quiet, loads them together and records one outside entry. If that replaced a value set in the editor, a notice stays on screen with "restore mine". While a file cannot be read, editing and export stop with the error and its line; the only write offered is to restore the last good version, which first saves the broken file.

**Checks** (`check`, JSON output). Every finding has a code, a severity, the outputs it concerns, a scene, an element, a time and a suggested fix. Every listed output is checked. Errors: missing file or font, cue not defined or not spoken, clip shorter than its scene, fixed length shorter than the voice, two motions on one property at once, a rotating clip, a layout without a needed format, a missing translation (there is nothing to show in its place). Warnings: text that does not fit, element off the picture, low contrast, outdated voice or captions. Export is refused on errors in the outputs being exported. Bad input must never panic or give a wrong picture with exit code 0.

**Compiler.** Turns the project and one output into `film.json`. A scene with several clips becomes several engine scenes with a continuing `phase`, so its graphics do not restart. Lines are broken once, in film coordinates, for every scale. Eases the engine lacks are added to the engine.

**Media preparation.** Each clip is converted once with ffmpeg to what the engine expects (size, crop, frame rate, colour) and cached by content. A clip's scale motion and its crop per format are baked in here. The preview uses a copy of that result with frequent keyframes and the same frames. Assets are watched: a replaced file makes its pieces stale, with a note that undo does not bring the old file back.

**Clip layers in the engine.** Today a scene is two painted plates with one clip between them. It becomes an ordered stack of plates and clips. One opaque clip that stands still keeps today's fast copy; other clips are blended with their transparency, only where the picture changed. The speed target for the first test film stays as it is.

**Transitions.** (Built differently: the earlier scene goes on under the new one, and nothing moves in time; see AGENTS.md.) Two scenes overlap for the length of the transition, so the film gets shorter by that length. The overlap is its own piece: both scenes are drawn as usual and the finished frames are mixed, shifted or wiped. Both scenes' graphics and clips keep running. `check` reports speech that would overlap, a transition longer than half of either scene, and scenes that do not follow each other in some output. Music and voice are not faded by a transition; clip sound is.

**Sound.** Voice, clip sound, music and effects with in point, volume, fades, true stereo, music lowered under speech and final loudness of -14 LUFS / -1 dBTP. The lowering and loudness logic is ported from `tools/film.py` in https://github.com/Hiszpan/youtube-film-kit (commit `e76a3a3`, functions `music_level` and `sound`). The author agrees; a licence file should be there before AgentFrames is distributed. The mix is made before rendering and handed to the engine as one file.

## MCP and CLI

The same set in both; the CLI prints JSON with `--json`.

| Action | What it gives |
|---|---|
| `get` | Outline of the film, or one scene, layout, token set or the notes in full |
| `edit` | Applies a list of operations; answers with the new revision and the findings |
| `check` | All findings |
| `frame` | Pictures at given times, or a contact sheet of the film |
| `render` | Starts an export, reports progress and the resulting file |
| `history` | Changes since a revision, undo |
| `notes` | Reads and resolves the user's remarks |
| `selection` | What the user has selected in the open editor, and the time |
| `schema` | The format with examples, so an agent can start with no other documentation |

`selection` needs a running editor; everything else works without one. Exports need no approval gate in the tool, because rendering is cheap and local; agents ask through their own chat. **[call]**

## Editor

```
┌ Scenes ───┬──────────── Picture ────────────┬ Properties ────────┐
│ 1 Intro   │                                 │ Text  [Filtry    ] │
│ 2 Overview│   click selects, drag moves,    │ Style [heading  v] │
│ 3 Filter ◄│   handles resize and rotate     │ Colour ■ x 180 y 34│
│ 4 Outro   │                                 │ Applies to:        │
│ + scene   │                                 │ (•) this scene     │
│           │   ▶ 0:28.4 / 0:59   PL ▾ play ▾ ▭▯│ ( ) whole template │
├───────────┴─────────────────────────────────┤ Note for the agent │
│ scenes   ▌Intro▐▌Overview▐▌ Filter  ▐▌Outro▐│ [................] │
│ elements   ◆──◆ heading     ◆──◆ sticker    │ ⚠ 1 warning        │
│ voice / music ▁▃▅▂▁▃▅▇▅▂▁▁▂▃▅▃▁             │ [Export]           │
└─────────────────────────────────────────────┴────────────────────┘
```

- **Scope is always visible.** A change of an element goes to this scene (an override) or to the template (every scene with that layout). Default: texts, clips and anything moved, resized or rotated on the picture go to this scene; colours, text styles and presets go to the template. **[call]** A property changed in this scene is marked and can be reset. Applying a change to the template also removes this scene's own value for it, and lists other scenes that keep theirs.
- **Playback** plays cached MP4 pieces rendered by the engine. After an edit only the changed stretch is rendered again, starting at the playhead. An outdated piece is never shown as current: the timeline marks it and playback waits with a visible "rendering" state.
- **Paused** shows an exact frame from a renderer that stays in memory.
- **Dragging** uses three pictures from the engine: what is below the element, the element, and what is above it. The exact frame replaces them on release. A drag moves the element's box, so its whole animation moves along; a keyframe changes only when it is selected in the timeline. The browser draws only handles and guides.
- **Timeline**: change scene length and order, trim clips, move and stretch animations, edit keyframes and eases, pin a time to a spoken phrase. Dragging the end of a "voice" scene changes its tail and cannot cut into the voice.
- **Variants**: switches above the timeline choose language, cut and format. A text edit changes the value now on screen, and the field says where else that value is used, with "only here" to split it. Moving something changes only the format on screen.
- **Export** freezes one revision; the editor says when the film has changed since.
- **Styles**: edit tokens, text styles and presets, with the scenes they affect listed.
- Keyboard: space, arrows, undo and redo, delete, duplicate. Empty, loading, stale and error states are designed, not left blank.
- React, TypeScript and Vite. **[call]** The interface language is English. **[call]**

The server listens on 127.0.0.1, checks `Host` and `Origin`, and serves only files of the open project.

## Known facts that shape the work

- After one caption edit the 59 s film is ready again in about 1 s at 1080p (`--cache`, x264-quick). One still takes 0.16-0.37 s, because each starts a process, decodes and writes a PNG through ffmpeg.
- How fast a renderer kept in memory gives a still is not measured. Phase 3 starts by measuring it; the target is under 100 ms outside clip seeks.
- Engine faults to fix first: `#fff` and names such as `red` give wrong colours silently, other names panic; clips with another frame rate or size break or play wrongly; stereo is reduced to the left channel; a film without sound panics; clips are always read as BT.601.
- The engine takes one opaque, unscaled, square-cornered clip per scene and has no transitions. The Gilded Gameroom promo also needs rounded corners on a clip, linear gradients on shapes and text, outlines and font weights. These are engine work in phases 1 and 2.
- The 1 s figure is for a mostly still scene. A 20 s scene of moving clips will take longer, which is why pieces are per clip.
- Several clips, transparency and transitions change the whole picture and cost more per frame than a still recording. By how much is not measured.
- Nothing prunes the cache. The server has to.
- The speed advantage was measured on mostly still pictures. Full-motion films gain less.

## Order of work

Each phase gets its own plan and ends with something usable.

1. **Format and command line.** `script.json`, `template.json`, variants, compiler, checks, media preparation, sound, `get`, `edit`, `check`, `frame`, `render`, `schema`, history; engine faults, gradients, outlines, font weights. One clip at a time, hard cuts. Done when an agent, given only `schema`, writes a valid film, and both test films are rebuilt.
2. **Clip layers and transitions.** Several clips at once, transparency, rounded corners, moving and fading clips, crossfade, slide, wipe. Done when a scene with a transparent character over a recording and all three transitions export correctly, and the first test film is as fast as before.
3. **Editor for the scenario, and MCP.** Server, playback, scenes, texts, clips, sound, transitions, variants, notes, undo, conflicts, live agent changes.
4. **Editing on the picture.** Selection, move, resize, rotate, properties, styles, scope, arranging the vertical format.
5. **Animation.** Element timeline, keyframes, eases, presets, cues.

The first version is all five.

**Test films:** `grank-videos/global-dashboard-linkedin` (voice, captions, screen recording) and `GildedGameroom/video/promo` (13 clips in one frame, 1.5 s each, stereo music, two languages). The first is compared with the present hand-made export; differences come only from rounding scene lengths to frames and are listed. The second is both cuts in both languages and has to reach about 36-40 dB PSNR per scene against its HyperFrames render, plus a look at the frames. Its rounded clip corners arrive in phase 2. One of its scenes is also arranged in the vertical format.

**Tests.** The project has none today. The format, operations, conflicts, compiler and checks get automated tests, because agents depend on them. Pictures keep the current method: lossless hash and PSNR.

## Left to the builder

Exact field names, the operation list, crate choices, event transport, the look of the editor within the layout above, cache limits.

