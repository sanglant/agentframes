---
refs: ["src/project/library.rs", "src/project/templates.rs", "src/project/about.rs", "src/project/notes.rs#Suggestion", "src/app.rs#settle_suggestion", "src/editor/library.js", "tests/library.rs"]
tags: []
---

# The person's own files

Scope: How a film uses files that do not lie in its folder, what is written about files, and how an agent suggests them.

## Decisions

- A film names such a file `user:x.mp3` and never copies it: the files are often bought, and a copy would be committed with the film.
- The name becomes an absolute path where nothing can change it any more, because `dir.join` leaves such a path as it is: `place_files` for tracks, clips, voices and fonts, `Builder::build` for elements. The elements wait because `overrides`, `states` and fields, which also name files, are applied there.
- On the way out `library::shown` puts the name back into findings and errors, and `library::told` into every `src`. The page finds files by comparing `src`, so a path in an answer costs it the length and the wave of the file.
- A missing effect is only a warning, so that a film renders on a computer without the bought sounds.
- A suggestion is no note. An open note by the agent counts as a question to the person, and a note that is done disappears. That a suggestion was added is not stored: it counts while the film has the element or track that came of it, so undo needs to know nothing.
- Names follow the rules of Windows on every system (`library::fault`), because the film can be opened there.

- A template is a film in a folder and no format of its own, so everything that works on a film works on it. It is made and checked in a folder beside its place and then renamed, so a film with errors never replaces a good one. The one before goes to `templates/.before` and is never deleted by the program: people work in a template as in a film, and its history and files may be nowhere else.
- A template takes only files that the film names and that lie in the film. Files of the library stay there, and one outside of both is refused, or the next film would miss it.
- Elements with `from` or `to` and effects at a second are left out of a template: with other scenes they would lie over another moment.

## Gotchas

- `film\user:x` is a valid path on Windows: a hidden stream in a file called `user`. Whatever makes a file name out of a `src` has to take the sign away first, as `files::keep_timings` does.
- `Project::typed` is kept by revision, so nothing there may depend on whether a file exists.
- The library changes no revision. The page reads the list again when its window gets the focus.
- Codex hands only a fixed list of variables to an MCP server, so `agents.rs` passes `AGENTFRAMES_HOME` on.
