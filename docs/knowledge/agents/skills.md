---
refs: ["src/project/skills.rs", "src/agents.rs#request", "src/editor/skills.js", "tests/skills.rs"]
tags: []
---

# Skills, and what a film may tell an agent

Scope: How a person gives an agent their way of working, and how instructions that came with a film are kept from it.

Parent: [agents](../agents.md)

## Decisions

- AgentFrames has no skills of its own. They lie in the person's library or in a film, and the film's script names those it uses.
- An agent gets a copy in `.agentframes/agent/skills`, because its sandbox may only see the film's folder, and because the copy stays as it was allowed. The MCP tool `skills` answers with the same text and works everywhere.
- A skill that came with a film asks the person first, and again when any of its files changes. Only the editor can allow (`app::allow_skill`): this is the one action that MCP and the command line do not have, or an agent could allow itself.
- The person's message and notes count more than a skill, and the rules of the request as well. Tried with Claude Code: it followed a skill, but kept to a title that the message gave word for word.
- This protects from instructions that nobody has seen. It is no wall: an agent with a shell can read every file.

## Gotchas

- Claude Code started with `-p` asks nobody whether it may trust a folder. A hook in `.claude/settings.json` of the film's folder ran at once when this was tried, and did not with `--setting-sources user`. So it starts with that, and Codex with `project_doc_max_bytes=0`, until the person has allowed what lies in the folder (`skills::folders_own`). Antigravity has no such setting, so it is not started before that.
- Codex also lists skills of `.agents/skills`, for which `project_doc_max_bytes` changes nothing; `skills.include_instructions=false` keeps them out, and the person's own Codex skills with them.
- A film can contain links. The folder of the copies may lead to the person's own files, so nothing is written or cleared behind one (`is_real`), and `CLAUDE.md` or `.claude` may be one, so links are followed when the person is asked about them (`files_in`). In a skill of a film they count as not there.
- The description of a skill is an instruction too. `skills` and `notes` leave it out for agents until it is allowed.
- Only the film's own folder is looked at. Programs also read `CLAUDE.md` and `AGENTS.md` in the folders above it.
