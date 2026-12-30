# Notes to the agent: design

Status: approved by the user. Both steps are built; step 2 has a design of its own, `2026-12-30-animation-and-effects-design.md`.

## Intent

The user wants to tell an agent what to do or correct from inside the editor: on an element, on a stretch of the timeline, or scene by scene in the script. Until now the script view only stored texts; nobody told an agent about them. The first design (2026-12-28) already had `notes.json` for this, and it was never built.

Examples in the user's words: "the animation here is too linear", "let the elements in this scene fade in and up".

## What the user decided

- If an agent opened the editor, notes go to that agent, into the conversation it is in. If a person opened it, they choose among the installed programs: Claude Code, Codex or Antigravity (`agy`).
- An agent started from the editor may also use other files and commands in the film's folder.
- The script keeps its table, gets a brief of the whole film on top, and a field for what to do or correct at every scene.
- Notes first, the gaps in animation second.

## Approaches

| Approach | Trade-off |
|---|---|
| Copy a prompt to the clipboard | Works with everything, but it is work for the person every time, and no answer comes back. HyperFrames does this in its browser editor. |
| Only leave the notes for an agent to fetch | Nothing is started, but the person has to go to a terminal and say so. |
| **Start the program without a window, or hand the notes to an agent that waits** (chosen) | One button. Costs a small adapter for each program. |

## Notes

`notes.json` lies beside `script.json`. It is no part of the film's revision: a note changes no picture and must not cause a conflict.

```json
{ "notes": [{
  "id": "n1", "by": "person", "text": "This is too linear", "state": "open",
  "scene": "intro", "item": { "kind": "element", "id": "title" }, "output": "en-wide",
  "from": 0.4, "to": 1.2, "point": [0.42, 0.3],
  "revision": "75f44b8f4bbc", "at": 1798612000000,
  "replies": [{ "by": "agent", "text": "Now it overshoots a little.", "at": 1798612100000 }]
}] }
```

- Only `id`, `by`, `text`, `state` and `at` are always there. A note without `scene` is about the film.
- `from` and `to` are seconds from the start of the scene, or of the film without one, so a note moves with its scene. `point` is a share of the picture.
- `item.kind` is `element`, `clip`, `voice` or `audio`, as the editor's selection.
- `state`: `open` can still be changed, `sent` is with an agent, `done` has been answered. A reply by the person opens it again.
- Renaming a scene or an element renames it in the notes. A note whose scene is gone says `"gone": true` when it is read.
- The brief is `script/brief`, so it has history and undo like every text of the film.

## Handing over

What an agent gets is the same in both ways: the person's message, the notes with their places in words and as paths, what the person changed by hand since the last time, and the revision. Over MCP the notes come with pictures of their moments.

**To an open agent.** `agentframes open` knows by the environment that an agent runs it (`CLAUDECODE`, `CODEX_THREAD_ID`, `ANTIGRAVITY_AGENT`) and prints how to listen. MCP gets the tool `open`. The agent listens with `agentframes notes <film> --wait`, which ends when the person sends, or with the MCP tool `notes` and `wait`. Nothing can write into the terminal of another program, so an agent that does not listen finds the letter when it next asks, and the editor says that it is waiting.

**To a program started by the editor**, without a window, in the film's folder, and with AgentFrames as its MCP server. The next notes go on in the same conversation. One at a time; the editor shows what it does and can stop it.

| Program | Kept to the film's folder by |
|---|---|
| Codex | Its sandbox: `workspace-write`, network allowed, never asks |
| Antigravity | `--mode auto`: its sandbox, no network |
| Claude Code | `--permission-mode auto`: a reviewer judges every command, and the request tells it to stay in the folder. This is no wall. Its own sandbox does not start where unprivileged user namespaces are restricted, as on Ubuntu |

Found by trying each program; their help does not say all of it.

## Interface for the editor

| Request | Meaning |
|---|---|
| `GET /api/notes` | `{notes, agent}` |
| `POST /api/notes` | `{text, scene?, item?, output?, from?, to?, point?}` adds, `{id, text}` corrects an open note, `{id, reply}` answers and opens it again, `{remove: [ids]}` deletes. Answers as `GET` does |
| `POST /api/send` | `{to, notes: [ids], message?}`. Answers as `GET` does |
| `POST /api/agent/stop` | Stops the program that was started |
| `GET /api/revision` | Now also `notes`: a text that changes whenever `GET /api/notes` would answer something else |

`agent`:

```json
{
  "targets": [{ "id": "open", "name": "Claude Code", "listening": true }, { "id": "claude", "name": "Claude Code" }, { "id": "codex", "name": "Codex" }],
  "usual": "open",
  "changes": 3,
  "letter": { "name": "Claude Code", "notes": ["n1"], "at": 1798612000000 },
  "run": { "agent": "codex", "name": "Codex", "state": "running", "since": 1798612000000, "notes": ["n1"], "steps": ["Reads the film", "Changes the film"], "text": null }
}
```

- `targets` may be empty: nothing is installed. `open` is there only if an agent opened the editor or listens.
- `changes` is what the person changed by hand since the last sending, `null` before the first.
- `letter` waits for the open agent, until it takes it. What is sent to it meanwhile goes along; sending to a program takes the letter back.
- Something is sent if there are notes, a message, or changes by hand; otherwise it is refused, as while a program runs.
- `run.state`: `running`, `done`, `failed`, `stopped`. `text` is the last thing the agent said, or why it failed. Notes it did not answer are `open` again afterwards.

## Editor

- `C` or a button: the next click on the picture, a layer, a clip or the timeline is where the note belongs; a drag on the timeline gives it a stretch. A menu on what is selected does the same.
- Pins on the picture at the moment of the note, and marks on the timeline.
- A tab "Notes" beside the others on the right: open, with the agent, answered; the sending at its foot with the choice of the program, a message, and what the agent is doing.
- Script view: the brief on top; at every scene its notes and a field for a new one; the same sending.

## Order of work

1. `notes.rs`: the file, renames, letter and listener. Tests first.
2. `agents.rs`: which programs there are, their command lines, what their events mean. Tests with stand-ins, as for the speech programs.
3. Actions in `app.rs`, commands, MCP tools, server, guide.
4. The editor's interface.
5. One real run with each program.

## Not now

Several agents at once, notes drawn by hand on the picture, other programs than the three.

## Step 2: animation and effects

What HyperFrames (GSAP in a page) and Remotion (React) can do and the film format cannot. The user chose:

- Text by letter and word, and entrances one after the other (stagger).
- Spring, elastic and bounce, loops, and colour, size and shape as things to animate.
- Motion blur.
- More transitions, masks and blend modes.
- Effects as in these sections of https://www.remotion.dev/effects, written anew, because Remotion is not free for every use:
  - **Distort**: barrel distortion, chromatic aberration, magnify, fisheye, corner pin, page turn, sphere, cylinder, wave, skew, turbulent displace.
  - **Transform**: mirror, scale, tile, translate by share and by pixels.
  - **Blur & Shadow**: blur, lens blur, linear and radial progressive blur, region blur, zoom blur, drop shadow, long shadow, glow, outline, light trail.
  - **Color**: brightness, contrast, colour correction, key colour, curves, duotone, exposure, greyscale, hue, invert, levels, LUT, saturation, shadows and highlights, tint, white balance, vibrance, linear gradient, gradient tint, repeating gradient, thermal vision.
  - **Noise**: grain, noise displacement, white noise, fractal noise.
  - **Vignette**: amount, radius, centre, feather, roundness, colour or transparency.

Not chosen: speed of clips, Lottie, export with transparency.
