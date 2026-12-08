# Markdown tasks (no tracker)

For solo or short projects, tasks can live in a file in the workspace itself. Agents need no access setup, and tasks are versioned with everything else. Paste under `## Tools` in the workspace's `AGENTS.md`.

## A tasks file in the workspace

```markdown
- **Task tracker:** `notes/tasks.md` in this workspace, one line per task:
  `- [ ] <title> (plan: notes/plans/<file>.md)`, ticked `- [x]` when done.
  - Sections: `## Now`, `## Next`, `## Blocked` (say what's blocking each task), `## Done`. Move a task's line between sections as its plan's `status` changes: active → Now, draft → Next, blocked → Blocked, done or abandoned → Done (add "(abandoned: <why>)").
  - A plan's `task:` field holds `notes/tasks.md`, and the task's line links back to the plan.
  - Add tasks freely; ask before removing anyone else's.
```

Create the file once with the four headings, and commit changes to it with the `notes:` prefix like other notes.
