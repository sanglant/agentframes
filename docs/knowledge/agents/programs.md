---
refs: ["src/agents.rs#Program", "tests/agents.rs"]
tags: []
---

# Claude Code, Codex and Antigravity without a window

Scope: What each program needs to work on a film in the background, and what keeps it inside the film's folder.

Parent: [agents](../agents.md)

## Gotchas

- Claude Code's own sandbox does not start where unprivileged user namespaces are restricted, as on Ubuntu, and then no command runs at all; `--permission-mode auto` works there, but a command outside the folder can pass its reviewer.
- Claude Code in the background uses only the login of its own command line. That of the Claude app does not count, and WSL and Windows have one each; `advised` in `src/agents.rs` says so to the person.
- npm installs programs on Windows as a `.cmd` file, whose arguments pass through `cmd`. The servers for Claude Code therefore go into a file there (`Program::command`), and Rust refuses arguments with several lines, which Antigravity would need.
- Codex with `approval_policy="never"` refuses MCP tools that write unless the server has `default_tools_approval_mode="approve"`; without `never`, a user's `approvals_reviewer` lets commands leave the sandbox.
- Codex takes no `-s` or `-C` with `exec resume`, so the sandbox is given with `-c` and the folder by the working directory.
- Antigravity's `--sandbox` makes the film's folder read-only and commands allowed by `command(*)` still write outside it; `--mode auto` writes in the folder only, without network.
- Antigravity reads MCP servers only from files; `.agents/mcp_config.json` in a folder given with `--add-dir` works and leaves the film's folder clean.
