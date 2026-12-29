---
name: workbay
description: Manages multi-repo workspaces with the `wb` CLI, where each task gets its own git worktree and plans in notes/plans/ record which task owns which worktree. Use when the current directory or a parent has a workbay.toml, when the user mentions workbay or `wb`, or when work spans several repos or needs a new branch or worktree for a task, a checkout of a pull request, or an overview of changes, branches, and PRs across repos.
---

# workbay

`wb` manages a workspace: a directory with the repos a project needs, one git worktree per task, and notes and plans that people and agents share. Inside a workspace, its AGENTS.md is the operating manual; follow it where it differs from this skill.

## Layout

```text
workbay.toml              the repos the workspace uses, and why
repos/<repo>/             main clones, kept clean on the default branch
worktrees/<repo>/<slug>/  one worktree per task; all edits happen here. Files workbay adds
                          (like CLAUDE.local.md) are hidden from git: don't commit them
notes/plans/              plans; a plan's `repos:` frontmatter claims its worktrees
notes/<type>/             other documents (decisions, research, ...): `wb new --list`
```

Commands work from anywhere inside the workspace, or from elsewhere with `wb -C <dir> <command>`. Outside a workspace they fail with "not inside a workspace".

## Working on a task

1. `wb brief`: open plans, repos, worktrees, and problems; inside a worktree, the plan that owns it. Offline, fast, and always exits 0.
2. `wb status --json`: every clone and worktree (`.worktrees`), with `branch`, `changes`, `ahead`, `behind` (or `unpushed` without an upstream), `pull_request` (`?` when the lookup failed), and `plan_file` and `plan_status` of the plan that claims it. Leave alone a worktree another task's plan claims. `--offline` skips the PR lookups.
3. `wb plan new "Short title"`: creates a plan from the template and prints its path. Fill it in.
4. `wb worktree new <repo> <topic> --plan <plan>`: creates the worktree, prints its path (so `cd "$(wb worktree new api fix-login --plan fix-login)"` works), and records it in the plan's `repos:`, so `wb status` and other agents know who owns it. A new branch gets the user's prefix (with none, a workspace whose branches are prefixed refuses: `wb config set branch_prefix <you>`) and has no upstream, so its first push is `git push -u origin <branch>`; an existing branch is checked out as is. `--pr <number>` checks out a pull request, `--base <ref>` sets the starting point, and `--install` runs the dependency install. For a task across repos, name them comma-separated (`wb worktree new api,web <topic> --plan <plan>`): the same branch in each, all in the plan.
5. `wb plan note <plan> "<what it did; what's next>"` after each commit in a worktree, and whenever you stop or change course. Pass `--author <your name>` unless `WORKBAY_AUTHOR` is set. `wb plan show <plan>` prints the plan's state and latest entries.
6. When the work is finished: `wb plan done <plan>` (or `--abandoned`), then fill in the plan's Outcome section. `wb clean` removes worktrees whose plan is done or whose branch is merged, and keeps any with work that would be lost.

To join an existing workspace: `git clone` the workspace repo, then `wb sync` (clones its repos), `wb brief`, and `wb worktree new --plan <plan>` to recreate a plan's worktrees. Later `wb sync` runs also pull teammates' workspace commits.

A plan argument is its file name, the slug after the date (`fix-login`), a unique part of either, or the name of a worktree or branch it claims. Inside a worktree a plan claims, `wb plan note "<text>"`, `wb plan show`, and `wb plan done` default to that plan.

## Other commands

| Command | What it does |
|---|---|
| `wb repo add <url> --why "<reason>"` | Clone a repo into repos/ and record it in workbay.toml |
| `wb repo new <name> --why "<reason>"` | Start a repo that doesn't exist yet (no remote: ask the user to create one on their host, then `wb repo add <url> --name <name>`) |
| `wb new <type> "<title>"` | Create a document of a type the workspace defines (`wb new --list`), from its scaffold; prints its path. `wb plan new` is `wb new plan` |
| `wb plan check [<plan>]` | Where plans and git disagree (unlogged commits, unsaved plan edits, unclaimed worktrees, ...), with the fix for each; exits 1 if any. `--hook` is for agent hooks (Stop, PreCompact) |
| `wb status --by-plan --json` | Each plan's state (`waiting_on_you`, `ready_for_review`, `blocked`, `idle`, `active`, `draft`) and worktrees, most urgent first |
| `wb repo ls --json`, `wb wt ls --json`, `wb plan ls --json` | List repos, worktrees, or open plans (`--all` for every plan) |
| `wb plan show <plan> --json` | A plan's frontmatter, open steps, and whole progress log |
| `wb plan set <plan> status=active owner=<you>`, `wb plan step <plan> <n>` | Change plan fields (status, owner, waiting_on, task, pr) and check off steps, instead of editing the YAML |
| `wb worktree rm <repo> <worktree>` | Remove one worktree; refuses when work would be lost |
| `wb sync [<repo>...]` | Clone missing repos, fetch the rest, and fast-forward clean main clones |
| `wb cd <repo>[/<worktree>]` | Print the path of a clone, a worktree, or any workspace directory |
| `wb init <name>` | Create a workspace in ./name |
| `wb upgrade --dry-run`, then `wb upgrade` | Update the workspace from its template; fold in `.workbay/upgrade.diff` if it appears. `--split-decisions` moves an old `notes/decisions.md` into one file per decision |
| `wb doctor` | Check the setup and the workspace's documents (frontmatter, broken links); exits 1 if something is broken, or with `--strict` on gaps in strict document types |

## Rules

- Read state with `--json`, not the tables. Every JSON output is an object starting with `schema_version`. Results go to stdout, and notes and errors to stderr. `wb` exits 0 on success and 1 on failure.
- Clone and make worktrees with `wb`, not `git clone`, `git worktree add`, or `gh pr checkout`: `wb` also records ownership, copies `.env` files, and keeps worktrees where `wb status` and `wb clean` see them.
- Never commit, switch branches, or edit tracked files in `repos/<repo>`: `wb sync` and new worktrees depend on it staying clean. Untracked files like `.env` belong there, so new worktrees can copy them.
- `wb worktree rm` and `wb repo rm` refuse when work would be lost. Pass `--force` only when the user says to.
- `wb backup` pushes the workspace to GitHub, creating a repo the first time. Run it only when asked.
- `wb sync`, `wb status` without `--offline`, `--pr`, and `wb backup` need the network and git or gh credentials. In a sandbox they can fail; say so instead of retrying.

## Reference

Every command and flag: `wb help --all`, which matches the installed version, or [references/commands.md](references/commands.md). One command: `wb help <command>`.

If `wb` isn't installed: `brew install mujudev/tap/workbay`, or `cargo install workbay --locked`.
