# GitHub Issues

Paste under `## Tools` in the workspace's `AGENTS.md` and replace the `<placeholders>`. Uses the [GitHub CLI](https://cli.github.com), which workbay already uses for pull requests.

## Through the `gh` CLI

```markdown
- **Task tracker:** GitHub Issues in `<OWNER>/<REPO>`, through the `gh` CLI (already logged in).
  - This workspace's tasks: `gh issue list --repo <OWNER>/<REPO> --label <LABEL> --state open`.
  - Read one with `gh issue view <NUMBER> --repo <OWNER>/<REPO> --comments`.
  - One issue per plan. Put the issue's URL in the plan's `task:` field, and reference it in the PR description (`Fixes #<NUMBER>`) so merging closes it.
  - Status mapping, plan → GitHub: draft and active → open (add the `in progress` label when active, if the repo uses it), blocked → open with a comment saying what's blocking it, done → closed with `gh issue close <NUMBER> --reason completed` (or by the merged PR), abandoned → `gh issue close <NUMBER> --reason "not planned"` with a comment saying why.
  - Ask before `gh issue create`, `gh issue comment`, or closing an issue.
```

If the team tracks work on a GitHub Project board, add a line naming the project and its status field. `gh project item-list <NUMBER> --owner <OWNER>` lists its items.
