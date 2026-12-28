# Film Format and Command Line (Phase 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An agent can write, check, edit and render a film as `script.json` + `template.json` from the command line, with one clip at a time and hard cuts.

**Architecture:** The binary becomes a library plus a thin `main.rs`. A project is two JSON files edited by path-based operations with a shared history; a compiler resolves one output (language + cut + format) and lowers it to the existing `film.json` model, which the existing engine renders. Clips and sound are prepared with ffmpeg before the engine sees them.

**Tech Stack:** Rust 1.93, skia-safe 0.159, serde/serde_json, blake3, anyhow (new), ffmpeg/ffprobe on PATH.

**Spec:** `docs/superpowers/specs/2026-12-28-film-editor-design.md`

## Global Constraints

- One binary for any x86-64 CPU: no `target-cpu` flags; hot loops keep `#[multiversion]`.
- `film.json` files made by hand still render, with the same pixels as before (except where a listed engine fault is fixed).
- Bad input never panics and never gives a wrong picture with exit code 0.
- Nothing is written into source assets. Generated files go to `<project>/.agentframes/`.
- Code, JSON keys, messages and docs in English. Comments only for a why the code cannot show, one line.
- `rustfmt.toml`: `max_width = 140`, `use_small_heuristics = "Max"`.
- No new dependency except `anyhow` and the serde_json features `preserve_order` and `float_roundtrip`.
- **Commits:** the user has not asked for commits. Do the "Commit" steps only if the user agreed at the hand-off; otherwise skip them. Never push. No co-author trailers.
- Not in this phase: several clips at once, transparency, rounded clip corners, moving or fading clips, transitions, server, MCP, notes, editor. The format accepts `transition` and a corner radius on a clip; `check` reports them as `unsupported`.

## Review Focus

1. A project path with spaces, an apostrophe and Polish letters (`Film "Zażółć" d'Arc`): everything renders. (Task 1)
2. A Polish text longer than the English one, or one word wider than its box: lines break, nothing is cut silently, `check` says `text-overflow`. (Task 6)
3. Polish letters in the voice text: cues and captions land on the right moment, because positions are counted in characters, not bytes. (Task 5)
4. Phone footage: variable frame rate, rotation in the metadata, no sound track. It plays upright, at normal speed. (Task 8)
5. A film with no scenes, a zero-length scene, or an output whose `only` filters removed everything: a finding, not a crash. (Task 7)

## File Structure

| File | Responsibility |
|---|---|
| `src/lib.rs` | Module list |
| `src/main.rs` | Argument parsing and printing only |
| `src/render.rs` | `render`, `still`, `measure` moved out of `main.rs`, returning `Result` |
| `src/model.rs`, `draw.rs`, `frame.rs`, `tiles.rs`, `video.rs` | The engine, extended |
| `src/color.rs` | Colour parsing |
| `src/project/mod.rs` | `Project`: open, revision, save |
| `src/project/format.rs` | Typed script and template |
| `src/project/variant.rs` | Outputs and choice of per-name values |
| `src/project/ops.rs` | Operations on JSON, inverse, touched paths |
| `src/project/history.rs` | Lock, journal, entries, conflicts, undo |
| `src/project/voice.rs` | Voice timings, cues, captions |
| `src/project/layout.rs` | Boxes, text lines, rows and columns, repeat, overrides |
| `src/project/motion.rs` | Presets, keyframes, anchors to engine tweens |
| `src/project/compile.rs` | One output to `Film` |
| `src/project/media.rs` | Clip preparation and probing |
| `src/project/sound.rs` | The mix |
| `src/project/check.rs` | `Finding`, all checks |
| `src/project/guide.md` | Text of `agentframes schema` |
| `tests/*.rs`, `tests/fixtures/` | Integration tests; fixture font is Jost (OFL) from `GildedGameroom/video/promo/assets/fonts`, with its licence |
| `examples/linkedin/`, `examples/promo/` | The two test films; assets are referenced in the sibling repos |

---

### Task 1: Library, errors and engine faults

**Files:** Create `src/lib.rs`, `src/render.rs`, `src/color.rs`, `tests/engine.rs`, `tests/common/mod.rs`, `tests/fixtures/fonts/`. Modify `src/main.rs`, `src/model.rs`, `src/draw.rs:51-61`, `src/video.rs`, `Cargo.toml`.

**Interfaces:**
- Produces:
  - `color::parse(s: &str) -> anyhow::Result<skia_safe::Color>`: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`; anything else is an error naming the text.
  - `render::load(path: &Path) -> Result<(Film, PathBuf)>`
  - `render::validate(film: &Film, base: &Path) -> Vec<String>`: every problem that would panic or draw wrongly.
  - `render::render(film: &Film, base: &Path, out: &Path, o: &RenderOptions) -> Result<RenderReport>`; `RenderOptions { encoder: String, scale: usize, jobs, threads, chunk: Option<usize>, cache: Option<PathBuf> }`; `RenderReport { frames: usize, seconds: f64, scenes: Vec<SceneReport> }`
  - `render::still(film: &Film, base: &Path, seconds: f64, png: &Path) -> Result<()>`
  - `video::probe(path: &Path) -> Result<Media>`; `Media { w, h, fps: f64, constant_fps: bool, frames: usize, seconds: f64, matrix: Matrix, channels: u32, alpha: bool, rotation: i32 }`, `enum Matrix { Bt601, Bt709 }` (untagged = `Bt601`), `w`/`h` after rotation; audio-only files have `w == 0`.
  - `VideoLayer` gains `#[serde(default)] matrix: Matrix` with default `Bt601`; `Bt709` skips `to_bt709`.
  - Test helpers: `common::ffmpeg(args)`, `common::pixel(png, x, y) -> [u8; 3]`, `common::film(json) -> (Film, TempDir)`.

- [ ] **Step 1: Record the baseline before touching code**

```bash
./target/release/agentframes render film.json -o out/base.mp4 --encoder lossless
ffmpeg -v error -i out/base.mp4 -map 0:v -f md5 - | tee out/base.md5
```

- [ ] **Step 2: Write failing tests in `tests/engine.rs`**

```rust
color_short_hex:      parse("#fff") == parse("#ffffff"); parse("#0f08") == parse("#00ff0088")
color_names_refused:  parse("red"), parse("white"), parse("#ggg"), parse("") are Err containing the text
no_audio_renders:     film with `audio: []` renders; ffprobe shows an AAC stream as long as the picture
stereo_is_kept:       WAV with a tone only on the right -> output left below -80 dB, right above -30 dB
mono_level_is_kept:   mono WAV -> both sides within 0.5 dB of the source
bt709_clip:           testsrc encoded and tagged bt709 -> decoded output within 2 levels per plane of the source
wrong_size_refused:   640x360 and 1920x1080 clips declared 1280x720 -> Err naming both sizes, no output file
wrong_fps_refused:    60 fps clip in a 30 fps film -> Err naming both rates
clip_too_short:       Err naming the scene and the missing frames
awkward_path:         project in `Film "Zażółć" d'Arc` renders
bad_json_exit:        CLI on broken JSON, missing file, time outside the film -> exit 1, message on stderr, no "panicked"
no_temp_left:         after a failed render no new /tmp/agentframes-* folder exists
```

- [ ] **Step 3: Run** `cargo test --release --test engine`. Expected: FAIL (the library does not exist).
- [ ] **Step 4: Implement.** Move code without changing the drawing path. `validate` runs before any chunk starts and covers colours, fonts, images, SVG, path data, empty spans, clip size, rate and length, even clip position inside the film. Worker threads return `Result`; the first error stops the rest. Escape `'` as `'\''` in the concat list. `mix_audio` uses `pan` only for mono sources and `anullsrc` when there is no audio.
- [ ] **Step 5: Run the tests.** Expected: PASS.
- [ ] **Step 6: Compare with the baseline.** Repeat Step 1 into `out/now.mp4`. Expected: the same md5. Run `./quiet-bench.sh 3 x264-quick` and compare CPU seconds with a run of the old binary; expected within 3%.
- [ ] **Step 7: Commit** `refactor: engine as a library with checked input`

### Task 2: Gradients, outlines, font weight, eases

**Files:** Modify `src/model.rs`, `src/draw.rs`. Test `tests/drawing.rs`.

**Interfaces:**
- Produces in `model`:
  - `#[serde(untagged)] enum Fill { Solid(String), Linear { linear: Linear } }`, `struct Linear { angle: f32, stops: Vec<(f32, String)> }`, CSS angles (180 = top to bottom), across the node's box. Used by `Rect.fill`, `Path.fill` and `Span.color`.
  - `Rect.stroke: Option<Stroke>`, `struct Stroke { width: f32, color: String }`, drawn inside the box edge like a CSS border.
  - `Film.fonts: BTreeMap<String, Font>`, `#[serde(untagged)] enum Font { File(String), Weight { src: String, wght: f32 } }`
  - `Ease` is read from a string: today's names plus `power1In`, `power1InOut`, `power3InOut`, `expoIn`, `sineIn`, `sineOut`, `sineInOut`, `backIn(n)`, `backOut(n)`; `back2Out` equals `backOut(2)`. GSAP 3 formulas. `Ease::apply` becomes `pub`.

- [ ] **Step 1: Write failing tests**

```rust
linear_fill:        100x100 rect, angle 180, #000000 to #ffffff -> pixel at y=10 darker than 40, y=90 lighter than 215
gradient_text:      "■" filled red to blue -> top pixel red, bottom pixel blue
stroke_inside:      200x100 rect, stroke 4 -> x=2 stroke colour, x=6 fill colour, x=-1 background
weights_differ:     the same word in Jost 400 and 700 -> text_width differs by more than 2%
ease_values:        sineInOut(0.25)=0.146447, backOut(1.8)(0.5)=1.1, backIn(1.8)(0.5)=-0.1, power1In(0.5)=0.25, tolerance 1e-4
old_eases_parse:    every ease name in film.json parses and serialises to the same string
unknown_ease:       "bounce" -> Err listing the known names
```

- [ ] **Step 2: Run** `cargo test --release --test drawing`. Expected: FAIL.
- [ ] **Step 3: Implement.** `bounds` needs no change because the stroke is inside. The still-plate and shadow cache keys must include the new fields.
- [ ] **Step 4: Run the tests and repeat Task 1 Step 6.** Expected: PASS, same md5.
- [ ] **Step 5: Commit** `feat: gradients, outlines, font weights and more eases`

### Task 3: The format and variants

**Files:** Create `src/project/{mod,format,variant}.rs`, `tests/format.rs`, `tests/fixtures/small/{script,template}.json` (two scenes, two languages, two cuts, two formats, no clips).

**Interfaces:**
- Produces:
  - `format::Script { fps: f64, languages: Vec<String>, cuts: Vec<String>, formats: Vec<{ name, w, h }>, outputs: Vec<String>, voice: Pads { lead: 0.5, tail: 0.7 }, audio: Vec<Track>, master: Option<Master>, scenes: Vec<Scene> }`. `cuts` may be empty.
  - `Scene { id, layout, length: Length, fields: Map<String, Field>, clips: Vec<Clip>, voice: Option<Voice>, cues: Map<String, Cue>, elements: Vec<Placed>, overrides: Map<String, Map<String, Value>>, transition: Option<Transition>, only: Vec<String> }`
  - `Length = Seconds(f64) | "voice"`; `Field = String | Vec<Map<String, String>>`; `Cue = String | f64 | { phrase, nth }`; `Placed = { after: Option<element id>, element: Element }`
  - `Clip { id, slot, src, in: f64 (0), out: Option<f64>, focus: (f32, f32) (0.5, 0.5), sound: Option<f64 dB> }`; no `sound` means silent
  - `Voice { src, timings: Option<String>, text: Option<String>, made_from: Option<String>, lead, tail: Option<f64>, captions: Option<Vec<String>> }`
  - `Track { id, src, role: music|effect, at: TrackAt, in, out, volume: dB (0), under: dB (-10), fade_in (0.08), fade_out (0.8), loop: bool }`; `TrackAt = f64 | { scene, offset }`
  - `Template { tokens: { colors, fonts, text }, presets, layouts: Map<String, Layout> }`; `Layout { formats: Vec<String>, elements: Vec<Element> }`
  - `Element`: one flat struct with `id`, `kind` (`group rect radials path text image svg clip captions repeat`) and every property optional: `x y w h` (number or `"hug"` for w/h), `hidden`, `opacity`, `rotation`, `scale`, `origin`, `clip` (radius), `shadow`, `fill`, `stroke`, `radius`, `layers`, `d`, `src`, `field`, `style`, `color`, `align`, `valign`, `max_lines`, `max_chars`, `content`, `row`/`column` (`{ gap, align, justify, pad }`), `children`, `item`, `items`, `where`, `gap`, `states`, `motion`. A property that the kind does not use is an error.
  - `TextStyle { font, size, spacing, line_height, color, case: Option<"upper"> }`
  - All types `deny_unknown_fields`; `Element` is flat because serde does not support that together with `flatten`.
  - `variant::Output { name, language, cut: Option<String>, format }`; `variant::outputs(script: &Value) -> Result<Vec<Output>>`: an output name is its variant names joined by `-`, in any order, one per dimension in use.
  - `variant::resolve(v: &Value, o: &Output, names: &Names) -> (Value, Vec<Finding>)`: runs on raw JSON before typing. An object whose keys are all variant names, joins with `+`, or `*` is a choice. The key naming the most dimensions wins; a tie is `ambiguous-value`; no match is `no-value`.
  - `Project { dir, script: Value, template: Value }`, `Project::open(dir) -> Result<Project>`, `Project::typed(&self, o: &Output) -> Result<(Script, Template), Vec<Finding>>`, `Project::revision(&self) -> String` (12 hex digits of blake3 over both files).
  - `check::Finding { code: &'static str, severity: Error|Warning, outputs: Vec<String>, scene, element: Option<String>, time: Option<f64>, message: String, fix: Option<String> }`
  - Clips and motion entries need an `id` in the file (`missing-id` otherwise, with a free one as the fix). Only an operation that inserts or sets such an item without an id writes one into it: `c1`, `c2`, `m1`, lowest free number.

- [ ] **Step 1: Write failing tests**

```rust
small_film_opens:        fixture opens; 4 listed outputs resolve and type
most_specific_wins:      {"*":"a","pl":"b","pl+social":"c"} -> social-pl-wide "c", play-pl-wide "b", play-en-wide "a"
tie_is_error:            {"pl":"a","social":"b"} for social-pl -> ambiguous-value
missing_value:           {"en":"a"} for pl -> no-value with scene and field in the message
gradient_is_not_choice:  {"linear":{...}} stays as it is
name_clash:              a cut called "linear", or "pl" in two dimensions -> error naming it
unknown_field:           "opactiy" -> error with the path script/scenes/<id>/... and "did you mean opacity"
kind_mismatch:           "radius" on text -> error naming element and kind
duplicate_ids:           two scenes, or two elements in one layout -> error
order_is_kept:           open and save without edits -> byte-identical files (2-space pretty JSON)
```

- [ ] **Step 2: Run** `cargo test --release --test format`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: film project format with variants`

### Task 4: Operations and history

**Files:** Create `src/project/{ops,history}.rs`, `tests/edit.rs`.

**Interfaces:**
- Consumes: `Project`, `Project::typed`, `Finding`.
- Produces:
  - Paths: `script/scenes/filter/fields/label/pl`, `template/layouts/chapter/elements/logo/x`. In a list whose items have `id`, a step is the id. Element ids are unique per layout, so a path names the element directly, however deep it is nested. Keyframe tracks are one value.
  - `enum Op { Set { path, value }, Remove { path }, Insert { path /* list */, value, before: Option<id> }, Move { path /* item */, before: Option<id> }, Rename { path, id } }`, JSON tag `op`, lower case.
  - `ops::apply(p: &mut Project, ops: &[Op]) -> Result<Applied>`; `Applied { inverse: Vec<Op>, touched: Vec<String> }`. `Rename` updates `layout`, `slot`, `overrides`, `after`, cue, token, preset, scene and `where` references. `Remove` of something in use fails with the list of uses.
  - `ops::diff(old: &Project, new: &Project) -> Vec<Op>`, by id.
  - `history::Store::open(dir) -> Result<Store>` (finishes or drops a pending write); `Store::edit(&self, base: &str, author: Author, ops: Vec<Op>) -> Result<Entry, EditError>`; `Store::undo(&self, seq: u64, author) -> Result<Entry, EditError>`; `Store::since(&self, revision: &str) -> Result<Vec<Entry>>`
  - `Entry { seq, revision, parent, author: Editor|Agent|Outside, at, ops, inverse, touched, undoes: Option<u64>, script, template }`, one file `.agentframes/history/<seq>.json`.
  - `EditError::{ Conflict(Vec<{ path, current }>), Invalid(Vec<Finding>), InUse(Vec<String>), UnknownBase, Io }`

- [ ] **Step 1: Write failing tests**

```rust
inverse_restores:       for each Op kind: apply, apply inverse -> identical JSON
all_or_nothing:         second op invalid -> files and history unchanged
other_property_passes:  A sets logo/x, B (same base) sets label/pl -> both kept
same_property_conflict: both set logo/x -> Conflict with the current value
parent_conflict:        A removes scene "filter", B sets a field in it -> Conflict
reorder_no_conflict:    A moves a scene, B edits a text in it -> both kept
outside_edit_recorded:  file changed by hand -> next edit adds an Outside entry first; an edit of the same property conflicts
broken_file_blocks:     invalid JSON on disk -> edit fails with line and column, file untouched
rename_updates_refs:    rename element with overrides in two scenes -> both follow
remove_in_use:          remove token used by two elements -> InUse with both
undo_after_change:      undo of an entry whose value changed since -> Conflict; otherwise values return and a new entry exists
error_level:            missing clip file is saved; unknown layout is refused
too_deep:               an insert that nests elements deeper than 32 levels is refused before writing
crash_recovery:         pending.json with 0, 1 or 2 of the files renamed -> open gives fully old or fully new, never mixed
two_processes:          8 processes x 20 edits of different fields -> 160 entries, no value lost
```

- [ ] **Step 2: Run** `cargo test --release --test edit`. Expected: FAIL.
- [ ] **Step 3: Implement.** Lock with `std::fs::File::lock` on `.agentframes/lock`. Order of a write: read both files again; record an Outside entry if the hash differs from the last one; conflict check of `touched` against entries after `base` (equal path or one a prefix of the other); apply; type every output; write and sync `.agentframes/pending.json` with old and new contents; write temporary files and rename; write the entry; remove pending. A new project's first entry is Outside.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: edit operations with history and conflicts`

### Task 5: Voice, cues, captions

**Files:** Create `src/project/voice.rs`, `tests/voice.rs`, `tests/fixtures/voice/` (a short made-up alignment with Polish letters and a silent MP3 in base64).

**Interfaces:**
- Produces:
  - `voice::Spoken { audio: PathBuf, seconds: f64, text: String, starts: Vec<f64>, ends: Vec<f64> }`, one entry per character.
  - `voice::load(dir: &Path, v: &Voice) -> Result<Spoken>`: an ElevenLabs JSON (audio written once to `.agentframes/cache/voice/<hash>.mp3`), or an audio file with optional `timings` (`[[start, end, "word"], ...]`).
  - `Spoken::cue(&self, phrase: &str, nth: usize) -> Option<f64>`: exact match first, then ignoring case.
  - `voice::captions(s: &Spoken, max_chars: usize) -> Vec<Caption>`, `Caption { start, end, text }`; `voice::hand_captions(s: &Spoken, lines: &[String]) -> (Vec<Caption>, bool /* outdated */)`: each line takes as many spoken words as it has.
  - `voice::outdated(v: &Voice, s: &Spoken) -> bool`: `text` against `made_from` or the alignment text, white space ignored.

- [ ] **Step 1: Write failing tests**

```rust
linkedin_captions:  the 7 files in ../grank-videos/global-dashboard-linkedin/vo, placed at the voStart values of its assets/timeline.json
                    -> all captions equal that file's (text, start and end within 0.001); skipped with a message if the repo is absent
polish_cue:         cue "żółty przycisk" -> the start time of its first letter
second_occurrence:  nth 2 differs from nth 1; nth 3 is None
hand_lines:         corrected lines keep the times of their words; one word more -> outdated = true
stale_voice:        text "Add filter" with alignment "Add a filter" -> outdated
```

- [ ] **Step 2: Run** `cargo test --release --test voice`. Expected: FAIL.
- [ ] **Step 3: Implement.** Port the line rule from `grank-videos/template/scripts/build-timeline.mjs` (`splitAt`, `fits`, `halve`), lengths counted as there.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: voice timings, cues and captions`

### Task 6: Layout

**Files:** Create `src/project/layout.rs`, `tests/layout.rs`.

**Interfaces:**
- Consumes: `Script`, `Template`, `Scene`, `draw::Assets::text_width`.
- Produces:
  - `layout::Placed { id: String /* "chapters/filter/label" in repeats */, element: Element /* overrides and state applied */, rect: Rect /* absolute */, lines: Vec<Line>, children: Vec<Placed>, item: Option<(f64, f64)> /* caption start, end */ }`; `Line { spans: Vec<Span>, x, y, w, h }`
  - `layout::place(cx: &Context, scene: &Scene) -> (Vec<Placed>, Vec<Finding>)`; `Context { script, template, output, assets, spoken: &Map<scene id, Spoken>, format: (w, h) }`

- [ ] **Step 1: Write failing tests**

```rust
relative_boxes:     group at 90,10 with child at 5,5 -> child 95,15
hug_pill:           column, pad 16/40, text "Hello" -> width text+80, centred in 1920 by justify center
label_with_rules:   row, gap 32, [72 px rule, text, 72 px rule] -> rule edges 32 px from the text
wrap_and_align:     long text in 400 px, right aligned -> every line at most 400 wide, all right edges equal
long_word:          one word wider than the box -> stays on its own line, finding text-overflow
max_lines:          3 lines needed, max_lines 2 -> finding text-overflow with the needed height; all lines still placed
polish_override:    override {"logo":{"x":{"tall":60}}} -> applies in tall only
template_kept:      override of x leaves y from the template
extra_element:      Placed after "logo" -> directly above logo in the stack
repeat_scenes:      5 scenes, 3 with layout chapter, gap 16 -> 3 equal items; states before/current/after by position
repeat_fields:      item text reads that scene's field, not the current scene's
mixed_text:         content [{"field":"word"},{"text":".","color":"orange"}] -> two spans, one line
upper_case:         case upper turns "zażółć" into "ZAŻÓŁĆ"
```

- [ ] **Step 2: Run** `cargo test --release --test layout`. Expected: FAIL.
- [ ] **Step 3: Implement.** Two passes: sizes from the leaves up, positions from the root down. Rectangles that got their size from their content are rounded at both edges to whole pixels; text positions are not (this matches `captionsOf` in `export-linkedin.mjs`). Clip boxes are rounded to even numbers.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: layout with text lines, rows, columns and repeats`

### Task 7: Motion and compiler

**Files:** Create `src/project/{motion,compile}.rs`, `tests/compile.rs`.

**Interfaces:**
- Consumes: `layout::place`, `Spoken`, engine `Node`, `Tween`, `Film`.
- Produces:
  - Motion entry: `{ id, at, preset, with }` or `{ id, at, tracks, fit }`. `at` = seconds | `{"start": s}` | `{"end": s}` | `{"cue": name, "offset": s}` | `{"clip": id, "offset": s}` | `{"item": "start"|"end", "offset": s}` (captions). `tracks`: `{ "y": [[0, 48], [0.45, 0, "power3Out"]] }`; the ease belongs to the way into that keyframe, default `power1Out`. `fit: "end"` reads times as fractions up to the scene's end. Presets declare `params` with defaults, used as `"$name"` in tracks.
  - Properties: `opacity x y scale scaleX rotation blur clipRight clipBottom`. x, y and rotation add to the element's own value; the others replace it.
  - `motion::tweens(entries, cx) -> (State, Vec<Tween>, Vec<Finding>)`
  - `compile::compile(p: &Project, o: &Output) -> (Option<Compiled>, Vec<Finding>)`; `Compiled { film: Film, clips: Vec<ClipJob>, scenes: Vec<SceneTime { id, first, frames }>, talk: Vec<(f64, f64, String)> }`; `ClipJob { scene, clip, element, src, from: f64, frames: usize, w, h, focus, scale: Vec<Tween> }`

- [ ] **Step 1: Write failing tests**

```rust
two_keyframes:       one Tween with from, to, at, dur, ease; base holds the first value
jump:                [[0,0],[1,10],[1,0],[2,5]] -> value at 0.99 near 10, at 1.0 exactly 0
hold_between:        entry in at 0, entry out at 3 -> value constant from the end of in to 3
same_property_twice: overlapping entries on opacity -> motion-overlap with the element
cue_anchor:          at cue "open" -0.2 -> phrase start + voice lead - 0.2
missing_cue:         cue-undefined when the scene lacks it, cue-not-spoken when the voice lacks the phrase; both name language and scene
origin_center:       rotated element without origin turns around its centre
shadow_on_text:      text with shadow -> group with `drop` around it
frames_round_up:     fps 30, length 1.01 -> 31 frames, phase 0, next scene starts at 31
voice_length:        lead 0.5 + 2.0 + tail 0.7 -> 96 frames; different per language
clips_in_a_row:      3 clips of 1.5 s in a 4.5 s scene -> 3 engine scenes, phases 0, 1.5, 3.0, one continuing tween
clip_in_group:       elements before the clip land in `under`, after it in `over`, also inside the same group
clip_parent_moves:   parent with motion or opacity below 1 -> unsupported
only_filters:        scene with only ["social"] is absent from play outputs; repeat skips it too
empty_output:        no scenes left -> film-empty; length 0 -> scene-too-short
fps_ntsc:            fps 29.97 given as 30000/1001 text -> 60 s film has 1799 frames
```

- [ ] **Step 2: Run** `cargo test --release --test compile`. Expected: FAIL.
- [ ] **Step 3: Implement.** Frames of a scene: `ceil(length * fps - 1e-6)`. `fps` accepts a number or `"n/d"`; let `Script.fps` read both. Each keyframe segment is one `Tween`, in time order, because `Node::at` lets the later one win.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: compile a project into film.json`

### Task 8: Clip preparation

**Files:** Create `src/project/media.rs`, `tests/media.rs`.

**Interfaces:**
- Consumes: `ClipJob`, `video::probe`, `model::Ease::apply`.
- Produces: `media::prepare(dir: &Path, job: &ClipJob, fps: f64) -> Result<VideoLayer>`; `media::prepare_all(dir, jobs, fps) -> Result<Vec<VideoLayer>>`, at most 4 at a time. Results in `.agentframes/cache/clips/<key>.mp4`; the key covers the source's content hash, range, size, focus, scale motion and rate.

- [ ] **Step 1: Write failing tests** (sources made with `testsrc2` and burnt-in brightness = time)

```rust
untouched:        clip with the right size, constant rate and no motion -> source used directly, `first` = in * fps, matrix from its tag
rate_60_to_30:    frame n of the result shows source time n/30, within one source frame, also in the second chunk
cover_crop:       1920x1080 into 1080x1920 with focus 0.25,0.5 -> the middle of the result is source x = 480; focus 0,0.5 -> crop starts at source x = 0
rotated_phone:    clip with 90 degree rotation metadata -> upright
variable_rate:    clip joined from 24 and 60 fps parts -> right picture at 0.5 s and 1.5 s
silent_clip:      no audio stream -> prepares; `sound` set on it gives clip-without-sound
zoom_baked:       scale 1.03 to 1 in 0.6 s -> edge marker at the expected x (within 1 px) in frames 0, 9 and 18
cached:           second call runs no ffmpeg; changed source content prepares again
too_short:        range longer than the source -> clip-too-short with the missing seconds
```

- [ ] **Step 2: Run** `cargo test --release --test media`. Expected: FAIL.
- [ ] **Step 3: Implement.** ffmpeg filters: `fps`, `scale` to cover with lanczos, `crop`, then BT.709 limited range with tags; x264 `veryfast`, CRF 12, `-g 30`. With a scale motion, frames go through Skia as BGRA (cubic sampling, scale from the tweens per frame), because ffmpeg has no form for all eases. Write to a `.part` file and rename.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: prepare clips for the engine`

### Task 9: Sound

**Files:** Create `src/project/sound.rs`, `tests/sound.rs`. Modify `src/model.rs` (`Film.mix: Option<String>`, used instead of `audio` when set), `src/video.rs`.

**Interfaces:**
- Consumes: `Compiled.talk`, `Track`, `Clip.sound`, `Spoken`.
- Produces: `sound::mix(dir: &Path, script: &Script, c: &Compiled) -> Result<(PathBuf, Vec<Finding>)>`: 48 kHz stereo WAV in `.agentframes/cache/sound/<key>.wav`; `sound::music_level(talk, total_samples, solo_db, under_db) -> Vec<f32>`.

Port from `tools/film.py` of `youtube-film-kit` at `e76a3a3` (the author agreed; say so in a one-line comment): `music_level`, `loop_points`, `looped`, the master loop of `sound`. Values: speech -15 LUFS, music alone -20, under speech -30 (= `under` -10), down 0.8 s, up 1.2 s, no rise in gaps under 8 s inside a scene and 4 s between scenes, loop crossfade 1.5 s, master -14 LUFS, peak -1 dBTP. `"master": null` leaves the sum as it is.

- [ ] **Step 1: Write failing tests**

```rust
master_level:      voice + music -> integrated -14 +/- 0.3 LUFS, true peak at most -1 dBTP
music_goes_down:   music under speech is 9 to 11 dB below music alone
no_pumping:        two sentences 3 s apart in one scene -> level between them constant
in_point_fades:    in 1.9 -> first sample is source second 1.9; fades reach silence at both ends
stereo_music:      right-only music stays right-only
looped:            10 s track over 25 s -> no gap longer than 50 ms below -50 dB
scene_anchor:      effect at {scene:"b", offset:0.2} moves when scene a gets longer
clip_sound:        sound -6 is heard, without `sound` silent
missing_track:     missing-file finding with the track id
no_sound_at_all:   silent track as long as the film, no master loop
```

- [ ] **Step 2: Run** `cargo test --release --test sound`. Expected: FAIL.
- [ ] **Step 3: Implement.** Decode with ffmpeg to `f32le`, mix in memory, measure with `ebur128`, limit with `alimiter` at 192 kHz as in the source.
- [ ] **Step 4: Run.** Expected: PASS. Repeat Task 1 Step 6; expected same md5.
- [ ] **Step 5: Commit** `feat: sound mix with music under speech`

### Task 10: Checks

**Files:** Create `src/project/check.rs` (the type from Task 3 moves here), `tests/check.rs`.

**Interfaces:**
- Produces: `check::check(p: &Project, outputs: &[Output]) -> Vec<Finding>`: typed errors, `compile` findings and the checks below; the same finding in several outputs becomes one with several `outputs`; errors first, then by scene order.

| Severity | Codes |
|---|---|
| error | `missing-id` `no-value` `ambiguous-value` `unknown-field` `invalid-value` `kind-mismatch` `duplicate-id` `invalid-variant` `unknown-reference` `out-of-range` `missing-glyph` `missing-file` `not-a-font` `cue-undefined` `cue-not-spoken` `clip-too-short` `clip-without-sound` `length-below-voice` `motion-overlap` `format-missing` `scene-too-short` `film-empty` `unsupported` |
| warning | `text-overflow` `off-picture` `low-contrast` `voice-outdated` `captions-outdated` `field-unused` `override-unused` |

- [ ] **Step 1: Write failing tests:** one per code not covered by an earlier task, each asserting code, severity, scene, element and outputs. Also:

```rust
clean_film:            the fixture film gives no findings
one_language_only:     missing Polish value -> outputs lists only the pl ones
off_picture_at_rest:   element outside the picture only during its entrance -> no finding
contrast:              #777777 on #888888 text -> low-contrast with the ratio; white on a clip -> none, the background is unknown
suggestion:            every error has a non-empty `fix`
```

- [ ] **Step 2: Run** `cargo test --release --test check`. Expected: FAIL.
- [ ] **Step 3: Implement.** `unknown-reference` covers layout, field, colour, font, text style, preset, `$param`, slot, `after`, cue and scene names, each with the closest existing name. `out-of-range` covers lengths, sizes, times, fades and focus that make no sense (below 0, `out` before `in`, focus outside 0..1). `missing-glyph` names the letters a font lacks. Positions are judged at rest: the values after the last entrance and before the first exit. Contrast: WCAG ratio below 3 for text of 40 px and more, below 4.5 for smaller, against the nearest solid fill below that contains the text.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: film checks`

### Task 11: Commands and guide

**Files:** Modify `src/main.rs`. Create `src/project/guide.md`, `tests/cli.rs`.

**Interfaces:**

```
agentframes get <project> [path]                              JSON: outline with revision, or the value at a path
agentframes edit <project> <ops.json|-> --base REV [--json]   new revision and findings
agentframes check <project> [--output NAME] [--json]
agentframes frame <project> --output NAME --at 1,2.5 [-o DIR] | --sheet FILE.png
agentframes render <project> [--output NAME|all] [-o DIR] [--scale N] [--encoder E] [--json]
agentframes history <project> [--since REV] [--undo SEQ] [--json]
agentframes schema
```

- A path ending in `.json` keeps today's `render`, `frame` and `measure`. Default encoder for projects: `x264-quick`. Files are `<DIR>/<output>.mp4`, default `<project>/out/`.
- Exit codes: 0 done, 1 refused or errors found, 2 wrong usage. With `--json`, stdout is one JSON value and progress goes to stderr.
- `edit` records the author as `agent`. `get` without a path: revision, outputs with lengths, scenes with id, layout, start, seconds and texts, layouts with element ids, error and warning counts.
- `--sheet`: one picture per scene at its middle, with id and time, 4 per row.
- `render` freezes the project it read, uses `.agentframes/cache`, and deletes cached files unused for 30 days, then the oldest beyond 5 GB.

- [ ] **Step 1: Write failing tests**

```rust
edit_roundtrip:     get revision -> edit from stdin -> new revision; get shows the value
conflict_json:      stale base -> exit 1, JSON with path and current value
render_all:         2 outputs -> 2 files with the right sizes and lengths
render_refuses:     film with an error -> exit 1, no file, findings printed
frame_equals_video: frame at 2.5 s vs the same frame of a lossless render: PSNR above 45 dB
cache_second_run:   second render draws no scene
guide_examples:     every ```json block in guide.md marked `film` opens and checks without errors
guide_is_complete:  every Element property, ease, anchor, op and finding code occurs in guide.md
```

- [ ] **Step 2: Run** `cargo test --release --test cli`. Expected: FAIL.
- [ ] **Step 3: Implement**, and write `guide.md`: what the two files are, a complete minimal film, one section per concept with an example, all operations, all finding codes with their usual fix, and the loop get, edit, check, frame, render. Aim for under 400 lines.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: project commands and format guide`

### Task 12: Test film 1, LinkedIn

**Files:** Create `examples/linkedin/{script,template}.json`, `examples/compare-films.mjs`.

- [ ] **Step 1: Write the project** from `export-linkedin.mjs`: layouts `intro`, `chapter`, `outro`; length `voice` with intro lead 0.9; `master: null`.
- [ ] **Step 2: Run** `agentframes check examples/linkedin`. Expected: no errors.
- [ ] **Step 3: Compare each scene** with `film.json` rendered losslessly. `compare-films.mjs <new.mp4> <old.mp4> <new times> <old times>` lines up scene starts and prints PSNR per scene. The old film has fractional scene starts, so compare the static middle of each scene as well. Expected: at least 50 dB on frames without motion; every lower scene explained by a shift under one frame. Look at 10 frame pairs.
- [ ] **Step 4: Measure** the 4K render with `x264-quick` on a quiet machine, three rounds. Expected: within 5% of `film.json`.
- [ ] **Step 5: Commit** `feat: LinkedIn film as a project`

### Task 13: Test film 2, promo

**Files:** Create `examples/promo/{script,template}.json`.

- [ ] **Step 1: Write the project** from `GildedGameroom/video/promo` (`build.py`, `compositions/*.html`): languages en, pl; cuts play, social; formats wide and tall; one scene per game (13 clips of 1.5 s, 24 stills of 0.5 s); layouts `opening`, `card`, `shot`, `still`, `closing`; outputs for `wide` in both cuts and languages. Arrange layout `shot` for `tall` and add one short vertical cut in the same script (`only`), with its own output.
- [ ] **Step 2: Run** `agentframes check examples/promo`. Expected: no errors except `unsupported` for the rounded clip corners; remove the radius for now and note it in the Phase 2 list.
- [ ] **Step 3: Compare** each output with the finished file in `GildedGameroom/video/out/promo-video*.mp4` by scene. Expected: 36-40 dB or better, except the clip corners. Look at one frame per layout, and at the vertical scene.
- [ ] **Step 4: Listen** to the first 10 s and the end: stereo, no clipping, music starts and ends as in the original. If the agent cannot listen, compare spectrograms and levels per side and say so.
- [ ] **Step 5: Commit** `feat: promo film as a project`

### Task 14: An agent with only the guide, and docs

- [ ] **Step 1: Give a fresh agent** only the output of `agentframes schema`, a folder with one clip, one picture, one font and a voice file, and the task "20-second film with a title, a screen recording with captions and a closing card, in English and Polish". It may use only the `agentframes` command. Expected: `check` without errors and a rendered film. Every question or mistake it makes is a fault of the guide or the messages: fix it and repeat with a new agent until one run passes without help.
- [ ] **Step 2: Update `AGENTS.md`**: commands, how a film is made now, tests, limits; remove statements that are no longer true (no unit tests, one example of an export). Record in `docs/knowledge/` why variants are chosen on raw JSON before typing, why scene lengths round up to frames, and why clip zoom is baked.
- [ ] **Step 3: Run everything:** `cargo fmt --check`, `cargo clippy --release -- -D warnings`, `cargo test --release`, Task 1 Step 6. Expected: all pass, same md5.
- [ ] **Step 4: Commit** `docs: project format and commands`
