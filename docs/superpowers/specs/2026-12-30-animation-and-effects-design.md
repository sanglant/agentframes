# Animation and effects: design

Status: chosen by the user on 2026-12-30 from the comparison with HyperFrames and Remotion; they asked to build all of it with several agents at once. Built.

## Intent

An agent that is told "too linear", "let the letters come one by one" or "make this feel like film" has to find the means in the film format. So far it had 16 eases, 11 numbers to animate and 4 transitions.

## Limits that stay

- A film is data. No code, no browser, no GSAP. Every picture follows from the film and its time alone.
- What a film does not use costs nothing: the hash of a lossless render of an old film stays the same.
- Whatever the editor can do, the command line and MCP can do.

## One table for each thing

`effects::all()`, `passage::PASSAGES`, `ease` and `Blend` list what there is, with names, values, limits and a sentence each. Format, checks, guide, `agentframes effects`, the MCP tool `effects` and the editor (`GET /api/effects`) all read these tables. A new effect is one entry.

The shaders are our own. Remotion's code is not free for every use, so nothing is copied from it.

## Format

### Effects

```json
{ "id": "photo", "kind": "image", "src": "assets/a.jpg", "w": 800, "h": 600,
  "effects": [{ "id": "grain", "kind": "grain", "amount": 0.2 }, { "id": "wave", "kind": "wave", "amplitude": 12, "on": false }] }
```

On every element that shows something; on a group they change all of it together. They run in the order of the list, on the finished picture of the element and before its place, size, angle and opacity. `on` is `true` unless given. Lengths are pixels of the film, so 4K looks the same.

### What a track can animate

`tracks` take the eleven numbers of today and also:

| Track | Values |
|---|---|
| `w`, `h`, `radius` | Pixels. What lies inside an element keeps its place |
| `fill`, `color`, `stroke` | Colours by name or as hex: `[[0, "ink"], [0.5, "accent"]]` |
| `d` | Path data with the same commands in every keyframe |
| `<id of an effect>.<value>` | A number or a colour of this effect: `"wave.phase": [[0, 0], [2, 720, "none"]]` |

### Loops

`"repeat": 3` plays an entry three times more, `"repeat": "end"` until the element is gone. `"yoyo": true` goes back every second time, `"pause": 0.2` waits in between.

### One after the other

`"stagger": 0.05` or `{ "each": 0.05, "by": "letters", "from": "start" }` on an entry of `motion`. On a text `by` is `letters`, `words` (usual) or `lines`; on something with children or rows it is always those. `from` is `start`, `end`, `middle` or `random`. Every part gets the whole entry, later by `each` seconds for every step. Rotation and scale turn around the middle of the part.

### Eases

As in GSAP, and `spring`: `power4*`, `expoInOut`, `circ*`, `backInOut(n)`, `bounce*`, `elastic*(amplitude, period)`, `steps(n)`, `spring(damping)`.

### Motion blur

`"motion_blur": 180` on an element, or in the script for the whole film: the angle of a shutter, 0 to 720. Only what moves costs anything.

### Blending and masks

`"blend": "multiply"` on an element: how its colours mix with what lies below, inside the group around it.

`"mask": { "child": "window", "by": "alpha", "invert": false }` on something with children: the child with this id is not shown; the others are seen only where it is. `by` is `alpha` or `light`. The child can move, be a text, a path, a picture or a video.

### Transitions

`kind` may be any name in `passage::PASSAGES`, for scenes and for clips, with its values beside it: `{ "kind": "iris", "length": 0.6, "x": 0.3 }`.

## Engine

- `Node` gets `effects`, `turns` (colours and paths that change), `blend`, `mask` and `shutter`; `State` gets `w`, `h` and `radius`. `Node::now(t)` is the node with everything that changes put in place, so drawing and bounds do not have to know about it.
- An effect gets the picture of its element as an image at the resolution of the output and answers with another one. Where nothing in it moves, the result is kept.
- Blending, like `cover`, needs what lies below, so a clip below it is drawn and not copied.
- A shader transition is a `Shape::Passage` with both sides as nodes and its share of the way as a tween.

## Who does what

Each part has files that only one agent writes. Work happens in copies under `.worktrees/`; the lead puts it together.

| Part | Files |
|---|---|
| Foundation: format, nodes, checks, commands, guide | the rest |
| Colour and noise effects | `src/effects/color.rs`, `src/effects/noise.rs` |
| Blur, transform and distort effects | `src/effects/blur.rs`, `transform.rs`, `distort.rs` |
| Transitions, then blending, masks and motion blur | `src/passage.rs`, then `src/draw.rs` |
| Eases, then loops and stagger | `src/ease.rs`, then `src/project/motion.rs` and `nodes.rs` |
| Editor: effects, blending, masks, transitions | `src/editor/effects.js` and hooks |
| Editor: motion | `src/editor/motion.js`, `graph.js` and hooks |

## Done when

- Every effect, transition and ease has been looked at on a real picture, and the general tests of the tables hold for it.
- A film that uses all of it renders the same in the editor and in the export, in 1080p and in 4K.
- The two old hashes: the starter film and the demo film without anything new.
