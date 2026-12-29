# Guide

This guide follows one project from setup to cleanup. Each command has more options than shown here: `wb <command> --help` lists them, with examples.

## Set up once

Install `wb` (see the [README](../README.md#install)), then add shell integration and completions to your shell's startup file:

```sh
eval "$(wb shell-init zsh)"     # or bash; for fish: wb shell-init fish | source
source <(wb completions zsh)
```

Shell integration is a small `wb` function that lets `wb init`, `wb worktree new`, and `wb cd` change your directory. Without it they print the path instead, and you `cd` yourself.

Then check everything:

```sh
wb doctor
```

`wb doctor` checks git, gh, your config, and shell integration, and says how to fix what it finds. Run it inside a workspace to check that workspace too, its documents included: typed documents without frontmatter or required fields, still holding their scaffold's text, or accepted with no `owner`, an `AGENTS.md` Scope line left as the template wrote it, broken relative links, an `AGENTS.md` too long for agents to read every session, and files git can see that look like secrets, symlinks, or large binaries outside `assets/`. Those are warnings; `wb doctor --strict` fails on gaps in document types a template marks strict, for CI or a pre-commit hook.

Branches you create get a prefix, `<prefix>/<topic>`. By default it's your GitHub login, read from `gh`. To use something else, run `wb config set branch_prefix <you>`. [configuration.md](configuration.md) covers that and every other setting.

## Start a workspace

```sh
wb init billing-fix
```

This creates `./billing-fix` from the default template, makes it a git repo, commits the files, and, with shell integration, moves you into it. Run `wb init` with no name to turn the current directory into a workspace instead; workbay keeps any files it already has.

Open `AGENTS.md` and fill in two parts: the Scope line at the top and the Tools section, which tells agents where your tasks, notes, and docs live. [`examples/tools/`](../examples/tools/) has entries to paste for common trackers and wikis. `README.md` is for people: goals, status, and links.

Some useful variations:

```sh
wb init billing-fix --without claude     # no Claude Code files
wb init billing-fix --template mine      # your own template
wb init billing-fix --backup             # also create a private GitHub repo for it
```

## Add the repos you need

```sh
wb repo add git@github.com:acme/billing-api.git --why "the service we're fixing"
wb repo add git@github.com:acme/invoices-web.git --why "shows the rounded totals"
```

Each repo is cloned into `repos/<name>/` and recorded in `workbay.toml` with its reason. That record is what lets `wb sync` rebuild the workspace elsewhere, and the reason tells agents why the repo matters. `wb repo ls` lists them.

### A repo that doesn't exist yet

A project often starts with a repo nobody has created yet, like a new service that sits behind the gateway you added above:

```sh
wb repo new payments --why "the service we're building"
```

It's a new git repo in `repos/payments/` with an empty first commit, so worktrees can branch from it right away, and it's recorded in `workbay.toml` with no URL. It has no remote: workbay never creates one, because where you host code is your choice. Until it has one, its commits exist only on this machine. When you've created the repo on your host, `wb repo add <url> --name payments` connects it. A `post_repo_new` hook (see [configuration](configuration.md)) can run your own scaffolder in the new repo.

The clones in `repos/` stay on their default branch. Nobody commits, switches branches, or edits tracked files in them: they're the clean base that new worktrees start from. Untracked files like `.env` belong there, and new worktrees copy them (see `worktree.copy` in [configuration](configuration.md)).

## Work on a task

A task gets a plan and a worktree.

```sh
wb plan new "Fix rounding in invoices"
wb worktree new billing-api fix-rounding --plan fix-rounding
```

The plan is a Markdown file in `notes/plans/`, dated and named after the title. It holds the goal, the steps, and a progress log, so that a later session, or another agent, can pick up the work cold. Commands that take a plan accept its file name, the slug after the date (`fix-rounding`), a unique part of either, or the name of a worktree or branch it claims; inside a worktree a plan claims, `wb plan note`, `show`, and `done` can leave it out. Its frontmatter has a `repos:` block listing each worktree the task uses; `--plan` adds the new worktree to it, and marks a draft plan active:

```yaml
repos:
  - repo: billing-api
    branch: you/fix-rounding
    worktree: worktrees/billing-api/fix-rounding
    pr:
```

The worktree is a separate checkout at `worktrees/billing-api/fix-rounding/`, on a new branch `you/fix-rounding` that starts from the latest default branch. `wb worktree new` copies gitignored files like `.env` from the main clone, writes the template's [worktree files](templates.md#worktree-files) (with the Claude Code layer, a `CLAUDE.local.md` that points an agent started there back to the workspace, and the workspace's permissions and hooks), then prints the command that installs dependencies (`--install` runs it). Work, commit, push, and open a pull request there as usual. The new branch has no upstream yet, so push it the first time with `git push -u origin you/fix-rounding` (`wb worktree new` prints that).

A task that spans repos gets the same branch in each, recorded in one plan:

```sh
wb worktree new billing-api,invoices-web fix-rounding --plan fix-rounding
```

It checks every repo first (each is cloned, each worktree path is free), then makes `worktrees/billing-api/fix-rounding/` and `worktrees/invoices-web/fix-rounding/` on `you/fix-rounding`, and prints the first one's path. `wb status --by-plan` shows the plan's worktrees and pull requests together, `wb brief` inside one names the others, and `wb worktree rm billing-api,invoices-web fix-rounding` removes them.

As the work goes, log it:

```sh
wb plan note fix-rounding "Rounding fixed for EUR; next: the other currencies"
wb plan step fix-rounding 1  # check off the first step (or by its text)
wb plan set fix-rounding waiting_on=review pr=https://github.com/acme/billing-api/pull/42
wb plan show fix-rounding    # status, worktrees, open steps, latest log entries
```

`wb plan note` appends a dated entry to the plan's progress log, with an author: `--author`, else `WORKBAY_AUTHOR`, else git's `user.name`. Agents pass their own name; the Claude Code layer sets `WORKBAY_AUTHOR=claude`. It also sets the plan's `updated` date. The frontmatter's `owner` and `waiting_on` (you, review, ci, or another plan) say who drives the plan and what it's waiting for; `wb plan set` changes them, and `status`, `task`, and the worktree's `pr`, without editing the YAML by hand.

Other ways to start a worktree:

```sh
wb worktree new billing-api feature/search    # an existing branch, checked out as is
wb worktree new billing-api --pr 123          # someone's pull request, forks included (needs gh)
wb worktree new billing-api spike --base v2.0 # a new branch starting at a tag or commit
```

Move around with `wb cd`:

```sh
wb cd                           # the workspace root
wb cd billing-api               # repos/billing-api
wb cd billing-api/fix-rounding  # worktrees/billing-api/fix-rounding
wb cd fix-rounding              # the same, when no other repo has a worktree by that name
```

## Write things down

Plans are one of the workspace's document types. The default template has five more, each in its own directory under `notes/` with a scaffold to start from:

| Type | For | Named |
|---|---|---|
| `decision` | a choice someone might later question: the options, and why we picked one | `notes/decisions/0001-use-postgres.md` |
| `research` | what we found out, with sources and dates | `notes/research/2026-01-02-caching-options.md` |
| `runbook` | a recurring or emergency task, step by step | `notes/runbooks/rotate-api-keys.md` |
| `postmortem` | what went wrong, why, and the follow-ups | `notes/postmortems/2026-01-02-login-outage.md` |
| `spec` | how something should work, before it's built | `notes/specs/billing-export.md` |

```sh
wb new decision "Use Postgres"   # prints notes/decisions/0001-use-postgres.md
wb new --list                    # the workspace's types, with their required fields
```

They share frontmatter fields (`type`, `status`, `created`, `updated`, `owner`, `plan`, `repos`, `tags`, `supersedes`, `superseded_by`, `links`), and the workspace's `AGENTS.md` tells agents when to write each. Anything else can be a free-form note in `notes/`. A template can add types or change these (see [document types](templates.md#document-types)).

## See where everything stands

```sh
wb status
```

`wb status` shows every main clone and worktree: its branch, uncommitted changes, commits behind and ahead of its upstream, its pull request, and the plan that owns it. It looks up pull requests with `gh`; `--offline` skips that, and `--json` prints the same data for scripts.

`wb status --by-plan` groups the same worktrees by plan, most urgent first, with what each plan needs. It works that out from the plan and git, so nobody has to keep it current:

- **waiting on you:** the plan's `waiting_on` is `you`.
- **ready for review:** `waiting_on: review`, or an open pull request on one of its worktrees.
- **blocked:** `status: blocked`, or waiting on `ci` or another plan.
- **idle:** active, with no log entry, plan edit, or commit for 7 days (`plans.idle_days` in the [config](configuration.md#plans)).

Worktrees no plan claims are listed after the plans, then any drift: places where a plan and git disagree.

- **Unlogged commits:** commits in a plan's worktrees made since its last `wb plan note` (which records each worktree's commit), or, for a log edited by hand, dated after its last entry.
- **Merged but open:** a plan that's still open, while its worktree's branch is merged: a merged pull request (with `gh`), or, offline, a pushed branch the default branch has (as of the last fetch).
- **Unpushed work:** a done or abandoned plan whose worktree has commits on no remote.
- **Missing worktree:** an open plan names a worktree that doesn't exist. One whose branch is here or on the remote (a teammate's, or one a fresh clone hasn't recreated) isn't drift: `wb brief` lists it under "Not checked out on this machine", and `wb worktree new --plan <plan>` recreates it.
- **Unsaved edits:** plan changes not committed to the workspace, so other sessions and machines don't see them.
- **Unclaimed worktree:** a worktree no plan claims.
- **Edits in a main clone:** changes to tracked files in `repos/<repo>`, which should stay clean on its default branch (untracked files like `.env` are fine).

Each comes with what to do about it. `wb plan check` lists them (offline, so as of the last fetch, and without merged pull requests) and exits 1 when there are any, for scripts and agent hooks; `wb plan check <plan>` checks one plan. `wb brief` and `wb doctor` show them too, and also point out an active plan that still has the template's text in sections like Goal or Steps.

A branch with no upstream shows how many of its commits are on no remote yet (`no upstream, 2 unpushed` in `wb status`, `unpushed` in its JSON). A repo with no remote at all (see [A repo that doesn't exist yet](#a-repo-that-doesnt-exist-yet)) shows `local only (no remote)` (`local_only` in JSON), and `wb doctor` warns about it until it's connected.

`wb plan check --hook` is for agent hooks. It reads the hook's JSON on stdin and reminds the session about unlogged commits in the worktree it's in (or in every plan, at the workspace root). Claude Code's layer runs it twice:

- **When a turn ends** (`Stop`): it exits 2 with the reminder, so Claude logs before finishing. It reminds once per new commit, so commits another session made don't nag every turn, and never twice in a row. In a worktree session it also reminds, once per change, to commit the plan's edits to the workspace (a `wb plan note` leaves one), with the exact command.
- **Before compacting** (`PreCompact`): it asks the summary to keep the plan, its next step, and the unlogged commits. It never blocks compaction.

`wb brief` prints a shorter version with the open plans and their states, without touching the network. It's meant for the start of an agent session. Inside a worktree, it's about the plan that owns that worktree instead: its status, open steps, latest progress log entries, and the `wb plan note` command to log with. The Claude Code layer runs it automatically, and the default `AGENTS.md` tells other agents to run it.

`wb plan ls` lists open plans; `--all` includes finished ones.

## Work with agents

Start your agent in the workspace root, so it reads `AGENTS.md`. Its session procedures work with any agent:

- **Starting:** run `wb brief`, then read the README and your plan.
- **Catching up:** read the plans, `wb status`, and your tracker (if the Tools section names one), then brief you and recommend a next step.
- **Wrapping up:** update plans, notes, and tasks, offer to remove finished worktrees, commit the workspace changes, and push them if the workspace has a remote.

Ask your agent to catch up or wrap up. With Claude Code, `/catchup` and `/wrap` do it, and `claude --agent engineer` starts the workspace's engineer agent.

`AGENTS.md` also says who writes what in a plan. The session working in a worktree logs each commit with `wb plan note`; the plan's main session (the one you work with) keeps its status, owner, steps, and worktrees current.

Inside a workspace, `AGENTS.md` teaches agents `wb`. To teach them outside one too, for example to create a workspace when you ask for one, run `wb skill install`. It installs workbay's [Agent Skill](https://agentskills.io) in `~/.claude/skills/` for Claude Code and `~/.agents/skills/` for Codex, Cursor, GitHub Copilot, Gemini CLI, and others. Agents load a skill's short description at startup and read the rest only when a task matches it. Run it again after upgrading `wb`; `wb doctor` warns when the installed skill is out of date. `wb skill install --project` installs it in the current directory instead, to commit with a repo.

### Optional: the sandbox

Claude Code can run the agent's shell commands in [its sandbox](https://code.claude.com/docs/en/sandboxing). It's off by default. The `claude-sandbox` layer turns it on:

```sh
wb init billing-fix --with claude-sandbox
```

For an existing workspace, add `"claude-sandbox"` to `layers` in `workbay.toml` and run `wb upgrade`. To get it in every new workspace, set `layers = ["claude", "claude-sandbox"]` in your config.

Inside the sandbox, shell commands, and any scripts, build tools, or git hooks they start, can't read your SSH keys, cloud and registry credentials, or token variables like `GH_TOKEN`. Without it, Claude Code's deny rules keep Claude's file tools and simple commands like `cat` away from those files, but a script the agent runs could still read them.

The protection has costs:

- Network traffic goes through a proxy, and the first time a command reaches a new host, such as a package registry, Claude Code asks you.
- Work that needs credentials, like pushing over SSH, `gh`, `wb sync`, `wb backup`, or a dev server that loads `.env`, asks to run outside the sandbox, and you approve each time. `wb worktree new` still works inside: if it can't fetch, it starts the branch from the last fetch and says so.
- It runs on macOS, and on Linux and WSL2 with `bubblewrap` and `socat` installed. If it can't start, Claude Code refuses to run in the workspace rather than run without it.

### Several agents at once

Several agents can work in one workspace at once. Give each its own plan and worktree. The PLAN column in `wb status` shows who owns which worktree, and the default `AGENTS.md` tells agents not to touch a worktree another plan owns, and to stage only their own files when committing.

Agents commit workspace changes (plans, notes, decisions) to the workspace repo with message prefixes like `plan:` and `notes:`, so `git log` shows how the project evolved. Changes to `AGENTS.md` and agent configuration need your approval first.

## Keep repos current

```sh
wb sync
```

`wb sync` fetches every repo and fast-forwards each main clone that's clean and on its default branch. A clone with local changes is fetched and left alone. Repos listed in `workbay.toml` but missing from `repos/` are cloned. Name repos to sync only those: `wb sync billing-api`.

## Clean up

When the task is finished:

```sh
wb plan done fix-rounding    # or --abandoned; --note "Shipped in #42" for the log entry
wb clean --dry-run           # which worktrees are finished, and why
wb clean
```

`wb plan done` sets the plan's `status`, clears `waiting_on`, logs it, and reminds you to fill in its Outcome section and about steps left unchecked. Plans stay where they are, so links to them keep working.

`wb clean` removes every worktree whose work is finished: the plan that records it is done or abandoned, its merged pull request holds all its commits (it asks GitHub through `gh`, unless `--offline`), or its pushed branch is already in the default branch, even after the remote deleted it. A plan counts only for the worktrees its `repos:` block names by path, or by branch in the same repo. To remove one worktree, use `wb worktree rm billing-api fix-rounding`.

Both refuse if the worktree has uncommitted changes or commits that aren't on any remote; `wb worktree rm --force` overrides that. The one exception is a squash-merged pull request: its commits aren't on any remote anymore, but `wb clean` knows they're safe when the merged pull request's head is the worktree's HEAD or comes after it. `wb plan done` warns about commits newer than the plan's last log entry, so you can log them first. Afterwards the local branch is deleted if git considers it merged, and kept otherwise (squash merges, for example), with a note on how to delete it.

`wb repo rm <name>` removes a repo the workspace no longer needs. It runs the same checks on the main clone, and refuses while the repo still has worktrees.

## Back up and move to another machine

```sh
wb backup
```

The first time, `wb backup` creates a private GitHub repo for the workspace and pushes to it. After that it pushes to the same remote. Hosting elsewhere: create an empty repo there, `git remote add origin <url>` in the workspace, then `wb backup` pushes to it. The workspace repo holds your plans, notes, and configuration, and not the code: `repos/` and `worktrees/` are gitignored.

On another machine, or to join a teammate's workspace, clone the workspace repo and rebuild it:

```sh
git clone git@github.com:you/billing-fix.git && cd billing-fix
wb config set branch_prefix <you>       # your branch prefix, unless gh is logged in
wb sync                                 # clones every repo in workbay.toml
wb brief                                # what's going on, and what's waiting on you
wb worktree new --plan fix-rounding     # recreate a plan's worktrees, on their branches
```

Later, `wb sync` also brings in your teammates' workspace commits (plans, notes, `workbay.toml`) when that's a fast-forward, before syncing the repos, so a repo someone added gets cloned too. If your commits and theirs have diverged, it changes nothing and says to `git pull --rebase`; so does `wb backup` when the remote rejects your push. Your new branches get your own prefix (`wb config set branch_prefix <you>`, or your gh login), whoever created the workspace. Without one, `wb worktree new` won't create a branch in a workspace that recorded a prefix when it was created (its creator had one), and says how to set yours.

Only open workspaces from people you trust. A workspace's `workbay.toml` decides what `wb sync` clones, and its `.claude/settings.json` and `AGENTS.md` decide what agents are allowed to do there. workbay refuses names, URLs, variables, and symlinks that would make it act outside the workspace, but it can't vet what a workspace asks agents to do. The first `wb sync` of a cloned workspace says where it came from and how many commands its `.claude/settings.json` pre-approves, as a reminder to read them.

## Keep the workspace up to date

When workbay or your template changes, bring the workspace along:

```sh
wb upgrade --dry-run   # see what would change
wb upgrade             # apply it, then review with `git diff` and commit
```

Files the template owns are updated, `.claude/settings.json` is merged, and changes to files the workspace owns, like `AGENTS.md`, go to `.workbay/upgrade.diff` for you or an agent to fold in. A workspace that still keeps decisions in `notes/decisions.md` can move them into one file each with `wb upgrade --split-decisions`. [upgrades.md](upgrades.md) explains the details. To make a template of your own, see [templates.md](templates.md).

## When something goes wrong

Start with `wb doctor`. Errors from `wb` say what failed and what to try. Some common ones:

| Message | What to do |
|---|---|
| `not inside a workspace` | `cd` into a workspace, or pass `-C <dir>`. |
| `no clone at repos/<repo>` | Run `wb sync`, or `wb repo add <url>`. |
| `couldn't get your GitHub login from gh` | Log in with `gh auth login`, or set `branch_prefix` in your config. |
| `you have no branch prefix of your own` | Run `wb config set branch_prefix <you>` (or log in to gh), then rerun. |
| `... has N uncommitted change(s)` from `wb worktree rm` | Commit or stash the changes, or pass `--force` to discard them. |
| `... is a symlink` | workbay doesn't follow symlinks inside `.workbay/`. Restore it from git. |
