---
status: draft            # draft | active | blocked | done | abandoned
created: YYYY-MM-DD
updated: YYYY-MM-DD
task:                    # link to the task in your tracker, if the project uses one
repos:                   # one entry per worktree this plan uses; `wb status` reads this
  - repo: <repo>
    branch: <branch>
    worktree: worktrees/<repo>/<topic>
    pr:                  # PR URL once opened
---

# Title

## Goal

What "done" means, in terms someone could check.

## Context

Links to notes, references, issues, and discussions. Constraints that shape the work.

## Approach

The design and why. Include the testing approach from AGENTS.md:

- Greenfield: which phase we're in (POC, validate, rebuild with tests first).
- Existing code: which tests already cover this area, and how we'll extend them.

## Steps

- [ ] First step

## Progress log

Dated, append-only. Write enough for another agent or a later session to pick up the work cold.

- YYYY-MM-DD: Plan created.

## Open questions

## Outcome

Filled in when the plan is done or abandoned: what shipped, what changed from the plan, and follow-ups.
