---
refs: ["src/effects/mod.rs", "src/effects/rows.rs", "src/effects/motion.rs", "src/effects/screen.rs", "src/effects/drawn.rs", "src/passage.rs", "src/passage/cut.rs", "src/passage/swing.rs"]
tags: []
---

# Effects and transitions

Scope: Why the entries of the two tables are made as they are, and what to watch when one is added.

## Decisions

- An effect gets one picture and the time, never an earlier frame. So `duplicate-trail` repeats the same picture, and an echo of what has moved cannot be an effect. `light-trail` draws streaks out of bright parts, which is something else.
- What moves by itself takes its chance from whole steps of the time (`motion::swing`, `noise::chance`), with a little added before `floor`, because the time of a frame is a sum that may lie just below the step. `Field::frame` counts 240 a second and is only good for noise that is new in every frame.
- `pulse` rises in the last 50 ms before a beat, so that it is largest on the beat itself and not after it.
- `strobe` flashes three times a second unless told otherwise: more can harm people with photosensitive epilepsy, and its description says so.
- `shape-cutout` and `paper-tear` first paint a picture that tells what lies where (`cut::laid`): red is paper or a border, green and blue stand for pictures. Skia only fills paths in it, which is fast and gives soft edges; loops then read the pictures. A turned picture painted by Skia takes several times as long.
- `shake` and `rgb-shake` leave the outline unless `edge` is `kept`, as the blurs do: a text has to shake as a whole. For `vhs` it is the other way round, because it is meant for whole pictures.

## Gotchas

- A pattern finer than about two points, as the lines of `crt` in the small picture of the editor, shows a coarse one that is not there. Its strength is multiplied by what a point averages out of it (`seen` in `screen::crt`).
- `rows::Taker` reads each point once. A picture that gets more than about 1.5 times smaller flickers with it; use `shrunk` first, or `Reader`.
- A number that enters a loop as `usize` and becomes `f32` keeps the loop slow; go through `i32`, or let `Way::places` fill the line.
- Edges of a text are found with its opacity as a part of the light (`drawn::EDGES`), or dark letters on nothing would have none. `sharpen` compares with the light of what is there (`light * a / opacity`), or outlines would get bright seams.
- Bright points for `sparkle` are looked for in a copy of 5 pixels of the film for one, so that a film in 4K has its stars in the same places.
- A row at 1080p takes 30 KB as numbers, so an effect that holds five rows at once waits for the memory more than it calculates. `spin`, `zoom` and `swirl` read both pictures again and blur them; they stay the slowest transitions. `examples/times.rs` gives time on the processor, but other programs on the same core still make it up to twice as long, so compare two entries in the same run.
- `.map` or `zip` over an array of four channels inside a loop left it scalar (`rows::slid` took ten times as long). Look for `ss` instructions in `objdump` if a loop is slower than its neighbours; naming the channels one by one helps.
