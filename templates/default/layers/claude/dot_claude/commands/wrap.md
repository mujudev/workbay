---
description: Wrap up this session - update plans, notes, and tasks, clean up worktrees, and commit workspace changes
argument-hint: "[anything to note about this session]"
disable-model-invocation: true
---

Wrap up this session so the next session, or another agent, can pick up the work cold.

Extra context from me: $ARGUMENTS

Work through these in order. Touch only the files and tasks this session worked on. Other agents may be active in this workspace.

1. **Plans.** For each plan this session touched:
   - Set `status`, `owner`, and `waiting_on`.
   - Tick finished steps; add new steps we found.
   - Log it with `wb plan note <plan> "..."`: what was done, what we learned, and the exact next step.
   - Check the `repos:` block: worktree, branch, and PR URL (`wb worktree new --plan` records the first two).
   - If the plan is finished, run `wb plan done <plan>` (or `--abandoned`) and fill in Outcome.
   - If this session did real work with no plan, create one with `wb plan new "<title>"` so the work isn't lost.
2. **Notes and decisions.** Write durable findings to `notes/`. Add an entry to `notes/decisions.md` for each choice someone might later question.
3. **README.** Update Status if the project's state changed, and Repos or Links if they changed.
4. **Tasks.** If AGENTS.md lists a task tracker under Tools, update each related task so its status matches the plan's `status` (in progress, blocked or abandoned with the reason, or done), and update its description if the scope changed. For a plan with no task, ask me whether to create one; if I say yes, put its link in the plan's `task:` field. If no tracker is listed, skip this step.
5. **Worktrees.** Run `wb status`.
   - Report any worktree this session used that has uncommitted or unpushed work. Don't push without asking.
   - Run `wb clean --dry-run` to list finished worktrees (plan done or branch merged) and ask whether to remove them. Remove only the ones I approve, with `wb worktree rm` (never `--force` unless I say so), or all of them with `wb clean` if I say so.
6. **Commit.** Stage only the workspace files this session changed (explicit paths, never `git add -A`), and commit with the prefixes from AGENTS.md (`plan:`, `notes:`, `refs:`, `readme:`, `scripts:`, `workspace:`). Split commits by prefix when that reads better. Don't commit AGENTS.md or `.claude/` changes I haven't approved.
7. **Back up.** If the workspace has a remote (`git remote get-url origin`), run `wb backup` to push it. If it has none, mention once that `wb backup` would create a private one.

Finish with a short summary: what was updated, the commits made (`git log --oneline` for them), the tasks changed, and anything left for me to decide.
