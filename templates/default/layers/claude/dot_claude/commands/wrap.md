---
description: Wrap up this session - update plans, notes, and tasks, clean up worktrees, and commit workspace changes
argument-hint: "[anything to note about this session]"
disable-model-invocation: true
---

Follow the "Wrapping up" procedure in AGENTS.md at the workspace root.

Extra context from me: $ARGUMENTS

If AGENTS.md has no "Wrapping up" section, look for it in `.workbay/upgrade.diff` (template changes not merged in yet), follow it from there, and mention that the diff needs reconciling. If neither has it, say so, then do the essentials: log each plan this session touched with `wb plan note`, write each decision the session made with `wb new decision "<title>"`, and commit the workspace files this session changed, staging explicit paths. Don't push, or run `wb backup`, without asking.
