---
refs: ["src/system.rs", "src/system/windows.rs"]
tags: []
---

# Windows

Scope: What Windows does in another way than Linux, and how the program deals with it.

## Decisions

- A program that has to end with all it starts belongs to a job object (`system::start`), which Windows closes however the editor ends. It is started suspended, or what it starts at once would stay outside. The editor that an MCP server opens lets its own programs leave the job, or a browser opened from it would be closed with it.
- Programs share the console of this one, and get `CREATE_NO_WINDOW` only if there is none: a console of its own costs each start of ffmpeg an extra process.
- A film on a mapped drive keeps its letter (`system::full`), because `cmd`, and so every program from npm, refuses a network folder to work in.
- A request from another website is refused also for `GET` (`server::is_own`): a look at `//host/folder` sends the login of the person to that host.

## Gotchas

- ffmpeg opens files so that others may write but not replace or delete them, and virus scanners hold new files for a moment. `system::rename` and `remove` try again for half a second, `settle` accepts a finished file with the same name of its content, and an export asks `can_replace` before it draws anything.
- `canonicalize` answers `\\?\C:\...`, which ffmpeg, `cmd` and people cannot use; always take `system::full`.
- `D:name` and `name:part` are valid paths that lead elsewhere, so names from outside go through `system::is_file_name`, and paths through `system::given`.
- The time of the last access is usually not kept, so `film::sweep` would delete what is in use; whoever takes a file from the cache calls `system::touch`.
- Programs in C read their arguments in an old encoding, so a speech program gets its model by name from the model's folder (`speech::near`).
- A folder cannot be opened as a file, so there is no `fsync` of it.
