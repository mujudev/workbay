---
description: Brief me on where this workspace stands - active plans, worktrees, PRs, and tasks
argument-hint: "[topic or plan name to focus on]"
disable-model-invocation: true
---

Follow the "Catching up" procedure in AGENTS.md at the workspace root. Read only: change nothing, commit nothing.

Focus: $ARGUMENTS (if empty, cover the whole workspace).

If AGENTS.md has no "Catching up" section, look for it in `.workbay/upgrade.diff` (template changes not merged in yet), follow it from there, and mention that the diff needs reconciling. If neither has it, say so, then brief me from `wb brief`, `wb status`, and the open plans (`wb plan show <plan>`).
