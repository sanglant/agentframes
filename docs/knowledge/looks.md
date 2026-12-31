---
refs: ["src/draw.rs", "src/frame.rs", "src/effects/mod.rs", "src/effects/rows.rs", "src/effects/motion.rs", "src/effects/screen.rs", "src/effects/drawn.rs", "src/passage.rs", "src/passage/cut.rs", "src/passage/swing.rs"]
tags: []
---

# Effects and transitions

Scope: Why the entries of the two tables are made as they are, what to watch when one is added, and how effects come and go and change what lies below.

## Decisions

- An effect gets one picture and the time, never an earlier frame. So `duplicate-trail` repeats the same picture, and an echo of what has moved cannot be an effect. `light-trail` draws streaks out of bright parts, which is something else.
- What moves by itself takes its chance from whole steps of the time (`motion::swing`, `noise::chance`), with a little added before `floor`, because the time of a frame is a sum that may lie just below the step. `Field::frame` counts 240 a second and is only good for noise that is new in every frame.
- `pulse` rises in the last 50 ms before a beat, so that it is largest on the beat itself and not after it.
- `strobe` flashes three times a second unless told otherwise: more can harm people with photosensitive epilepsy, and its description says so.
- `shape-cutout` and `paper-tear` first paint a picture that tells what lies where (`cut::laid`): red is paper or a border, green and blue stand for pictures. Skia only fills paths in it, which is fast and gives soft edges; loops then read the pictures. A turned picture painted by Skia takes several times as long.
- `shake` and `rgb-shake` leave the outline unless `edge` is `kept`, as the blurs do: a text has to shake as a whole. For `vhs` it is the other way round, because it is meant for whole pictures.
- An effect with a time (`model::During`) is mixed with the picture that it got, by `rows::mixed`, and not by changing its values: many effects have no value that means "nothing", and an opacity works for all of them. While its weight is 0 the node is drawn as if it had no such effect, so those frames are the same bytes as in a film without it.
- An `adjust` (`Shape::Adjust`) reads what is on the surface so far (`draw::below`), runs its effects on that, and puts the result in its place (`draw::replaced`), because the changed picture may be see-through where the old one was not. Where it is seen is painted as a white shape by the same code that paints everything else (`shape_of`), so opacity, masks, corners, angle and motion need nothing of their own.
- Beyond the edge of the film the picture is mirrored, as for a `cover`, or a blur would darken the edges. `Assets::screen` tells where that edge is. It is unset while something is painted on a surface of its own, where nothing really lies beyond.
- An `adjust` next to others in a group changes only these, whether the group fades or not, as `blend` does (`is_mixed`). Alone in its groups it works through them (`Node::adjust`), because the camera, times and transitions all put groups around nodes. For the same reason `Compiler::paint` gives it a camera group of its own.
- An `adjust` is never exposed for motion blur: what lies below has its blur already, and an effect would run up to 64 times for a frame.

## Gotchas

- An element that ends before one of its effects begins, as after its scene was made shorter, is no error: `nodes::effects` leaves that effect out, and `effect-unseen` tells it. `validate` would refuse a time that ends before it starts, and with it the film.
- `Plate::update` has to paint the whole area anew that an `adjust` or a cover reads (`draw::covers`), and never a part of it: outside of the painted boxes the plate still holds the finished picture, with the effect in it, which would then be changed twice. So `adjust` also works on the same area whatever the clip is.
- An `adjust` cannot change the recording that the engine copies in, which is not on the plate. `nodes::covers` lets clips be drawn then, and `validate` refuses such a `film.json`.
- A pattern finer than about two points, as the lines of `crt` in the small picture of the editor, shows a coarse one that is not there. Its strength is multiplied by what a point averages out of it (`seen` in `screen::crt`).
- `rows::Taker` reads each point once. A picture that gets more than about 1.5 times smaller flickers with it; use `shrunk` first, or `Reader`.
- A number that enters a loop as `usize` and becomes `f32` keeps the loop slow; go through `i32`, or let `Way::places` fill the line.
- Edges of a text are found with its opacity as a part of the light (`drawn::EDGES`), or dark letters on nothing would have none. `sharpen` compares with the light of what is there (`light * a / opacity`), or outlines would get bright seams.
- Bright points for `sparkle` are looked for in a copy of 5 pixels of the film for one, so that a film in 4K has its stars in the same places.
- A row at 1080p takes 30 KB as numbers, so an effect that holds five rows at once waits for the memory more than it calculates. `spin`, `zoom` and `swirl` read both pictures again and blur them; they stay the slowest transitions. `examples/times.rs` gives time on the processor, but other programs on the same core still make it up to twice as long, so compare two entries in the same run.
- `.map` or `zip` over an array of four channels inside a loop left it scalar (`rows::slid` took ten times as long). Look for `ss` instructions in `objdump` if a loop is slower than its neighbours; naming the channels one by one helps.
