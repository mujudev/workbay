---
description: Brief me on where this workspace stands - active plans, worktrees, PRs, and tasks
argument-hint: "[topic or plan name to focus on]"
disable-model-invocation: true
---

Catch me up on this workspace. Read only: change nothing, commit nothing.

Focus: $ARGUMENTS (if empty, cover the whole workspace).

Gather all of this before writing anything:

1. **Project state.** Read the Status section of README.md.
2. **Plans.** Read every plan in `notes/plans/` whose `status` is `active`, `blocked`, or `draft` (skip `TEMPLATE.md`). With a focus, read the matching plan in full and skim the rest. For each, note the latest Progress log entry and the unchecked steps (`wb plan show <plan>` prints both).
3. **Repos.** Run `wb status`. Note uncommitted work, commits not pushed, and each PR's state.
4. **Tasks.** If AGENTS.md lists a task tracker under Tools, list this workspace's open tasks there, the way AGENTS.md describes. Note overdue and blocked tasks. If no tracker is listed, skip this step.
5. **Loose ends.** Look for:
   - `.workbay/upgrade.diff` (template changes waiting to be reconciled)
   - uncommitted files at the workspace root (`git status --short`)
   - open plans whose `updated` date is more than 7 days old
   - open tasks with no plan, and plans with no `task:` link (only if there's a tracker)
   - worktrees with no owning plan, and finished worktrees (`wb clean --dry-run --offline` lists them)

Then brief me, in this order and briefly:

- **Where things stand:** two or three sentences.
- **In flight:** one line per active plan (status, last progress, next step, worktree and PR).
- **Blocked or overdue:** with what's blocking each one.
- **Loose ends:** from step 5, only the ones that exist.
- **Recommended next step:** one recommendation and why. Not a menu.
