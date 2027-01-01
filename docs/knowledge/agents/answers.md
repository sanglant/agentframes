---
refs: ["src/brief.rs", "src/mcp.rs", "src/app.rs#Moments", "src/project/film.rs#moments", "src/video.rs#Clock", "tests/mcp.rs"]
tags: []
---

# Answers over MCP

Scope: What keeps the work over MCP cheap for an agent, and how it sees moments of a film.

Parent: [agents](../agents.md)

## Decisions

- Long answers come in two steps: first names, then in full what is asked for (`guide` with `topics`, `effects` with `names`, `timeline` with `scene`). The command line and the editor keep the whole answers, because programs read them.
- An agent pays for its whole conversation again with every call, so tools take several things at once (`paths`, `topics`, `names`, `times`), and `edit` can answer with a picture (`show`).
- `edit` leaves out the operations that were sent, and keeps those to which the program added an id. Warnings are told once for each film and server process (`Session::read`); errors every time, because they stop a render. `check` always tells all.
- Several moments share one picture of at most 1568 pixels on the longer side and 1.15 million in all: models make a larger one smaller, and it costs more.
- Several moments are drawn as in the editor (`film::quick`), one moment exactly as in the export (`film::picture`). The exact way takes seconds for each picture, and in a small one nobody sees the difference.
- What `project` means stands in the instructions of the server and not with each of the tools, which a program sends with every conversation.

## Gotchas

- ffmpeg takes the first frame that does not begin before the time of `-ss`. A time rounded to milliseconds can lie after its own frame, so `video::Clock::seek` gives a time between two frames.
- A phone records at an uneven rate, and the average tells neither which frame shows at a second nor its number. `video::Clock` then reads the times of all frames. It also does for MKV and WebM, which do not tell how long the pictures last; the sound may go on longer than they do.
- Asking a `Value` by index for something that is not there writes `null` into it when it is borrowed to be changed. `brief.rs` and `templates.rs` use `get_mut` and `pointer_mut`.
