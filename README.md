# workbay

**`wb` sets up a workspace for each project you work on, for you and your coding agents.** A workspace is one directory holding the repos a project touches, a git worktree per task, plans and notes that outlive a chat session, and an `AGENTS.md` that tells every agent how you work.

```console
$ wb init billing-fix
$ wb repo add git@github.com:acme/billing-api.git --why "the service we're fixing"
$ wb plan new "Fix rounding in invoices"
$ wb worktree new billing-api fix-rounding --plan fix-rounding
$ wb status
REPO         BRANCH            PATH                                CHANGES  BEHIND/AHEAD  PR            PLAN
billing-api  main              repos/billing-api                   0        -0 +0         (main clone)  -
billing-api  you/fix-rounding  worktrees/billing-api/fix-rounding  2        no upstream   -             2026-12-08-fix-rounding-in-invoices.md (draft)
```

It works with any agent that reads `AGENTS.md`, and ships an optional Claude Code layer: permissions, a session-start briefing, reminders to log unlogged commits, and `/catchup` and `/wrap` commands. It doesn't assume a task tracker, wiki, or notes app; you describe yours in `AGENTS.md`.

**Status: beta.** workbay stays below 1.0 while its commands settle. Until then, a release that breaks commands, flags, `--json` output, config, or templates bumps the minor version (0.1 → 0.2), and the changelog marks those changes as breaking. Other releases bump the patch version (0.1.0 → 0.1.1).

## Install

workbay runs on macOS and Linux. Windows isn't supported yet.

```sh
# Prebuilt binary
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/mujudev/workbay/releases/latest/download/workbay-installer.sh | sh

# Homebrew
brew install mujudev/tap/workbay

# From crates.io (needs Rust)
cargo install workbay --locked
```

It needs `git` 2.17 or newer. The [GitHub CLI](https://cli.github.com) (`gh`) is optional: pull request status, `wb worktree new --pr`, and `wb backup` use it.

Then turn on shell integration, so `wb init`, `wb worktree new`, and `wb cd` can move you to the directory they create, and add completions:

```sh
# ~/.zshrc (for bash, the same lines with "bash")
eval "$(wb shell-init zsh)"
source <(wb completions zsh)

# ~/.config/fish/config.fish
wb shell-init fish | source
wb completions fish | source
```

To teach your coding agents `wb` everywhere, not only inside a workspace, install its [Agent Skill](https://agentskills.io) for Claude Code, Codex, Cursor, and other agents that read skills:

```sh
wb skill install
```

`gh skill install mujudev/workbay workbay` and `npx skills add mujudev/workbay` also work, but `wb skill install` always matches your version of `wb`.

Run `wb doctor` to check the setup.

## Quick start

```sh
wb init my-project              # create ./my-project from the default template
cd my-project                   # automatic with shell integration
wb repo add <git-url> --why "what we need it for"
wb plan new "What I'm doing"    # notes/plans/YYYY-MM-DD-what-im-doing.md
wb worktree new <repo> <topic> --plan what-im-doing
                                # a worktree on a new branch <prefix>/<topic>, in the plan
```

Then start your agent in the workspace. With Claude Code: `claude --agent engineer`. Fill in the Tools section of `AGENTS.md` so agents know how to reach your tracker, notes, and wiki.

The [guide](docs/guide.md) walks through a whole project: setting up, starting tasks, running several agents at once, moving to another machine, and cleaning up.

## What's in a workspace

```text
my-project/
├── AGENTS.md            how agents work here: layout, worktrees, plans, testing, git
├── README.md            the human-facing summary
├── workbay.toml         the manifest: workspace name, template, and repos
├── repos/<repo>/        main clones, kept on the default branch (gitignored)
├── worktrees/<repo>/    one worktree per task (gitignored)
├── notes/
│   ├── plans/           one plan per task, YAML frontmatter that wb reads
│   ├── decisions/ ...   decisions, research, runbooks, postmortems, specs: `wb new <type>`
│   └── references/      collected docs and links
├── scripts/             project helper scripts
├── .workbay/            template baseline, for `wb upgrade` (committed)
└── CLAUDE.md, .claude/  the Claude Code layer, if you use it
```

The workspace is its own git repo. Repos and worktrees inside it are gitignored and listed in `workbay.toml`, so `wb sync` can rebuild them anywhere, and `wb backup` can keep the workspace itself in a private GitHub repo.

Plans tie it together. A plan's frontmatter names the worktrees it uses, so `wb status` shows which plan owns which worktree, and several agents can work in one workspace without stepping on each other.

## Commands

| Command | What it does |
|---|---|
| `wb init [name]` | Create a workspace in `./name`, or turn the current directory into one. `--template`, `--with`/`--without <layer>`, `--var key=value`, `--backup`. |
| `wb upgrade` | Pull in template changes without losing your edits. `--dry-run`. |
| `wb status` | Every clone and worktree: branch, uncommitted changes, ahead/behind, PR, owning plan. `--by-plan` groups them by plan, with what each needs (waiting on you, ready for review, blocked, idle). `--offline`, `--json`. |
| `wb brief` | A short offline snapshot for agent session-start hooks; in a worktree, of the plan that owns it. |
| `wb sync [repo...]` | Clone missing repos; fetch the rest and fast-forward clean main clones. In parallel. |
| `wb repo add <url>` | Clone into `repos/` and record it in `workbay.toml`. `--name`, `--why` (again for a recorded repo, to update its reason). |
| `wb repo new <name>` | Start a repo that doesn't exist yet, local until you create it on your host and connect it with `wb repo add <url> --name <name>`. |
| `wb repo ls`, `wb repo rm <name>` | List repos; remove one (refuses if work would be lost). |
| `wb worktree new <repo> <topic>` | Create a worktree (`api,web` for the same branch in several repos). New branches get your prefix; existing ones are checked out as is. `--plan <plan>` records it in a plan; `--pr <n>`, `--base <ref>`, `--install`. |
| `wb worktree ls`, `wb worktree rm <repo> <worktree>` | List worktrees (`--json`); remove one (refuses with uncommitted or unpushed work unless `--force`). |
| `wb new <type> "<title>"` | Create a document from its type's scaffold, like a plan; `--list` shows the workspace's types. Templates define the types. |
| `wb plan new "<title>"`, `wb plan ls` | Create a plan from `notes/plans/TEMPLATE.md` (the same as `wb new plan`); list open plans (`--all`, `--json`). |
| `wb plan check [<plan>]` | Where plans and git disagree: unlogged commits, unsaved plan edits, worktrees no plan claims, and more. Exits 1 if it finds any. |
| `wb plan note <plan> "<text>"`, `wb plan show <plan>` | Log progress in a plan, with a date and author; show its status, worktrees, open steps, and latest entries (`--json`). |
| `wb plan set <plan> key=value`, `wb plan step <plan> <n>` | Set a plan's status, owner, waiting_on, task, or PR; check off a step. No hand-editing YAML. |
| `wb plan done <plan>` | Mark a plan done (`--abandoned`), log it, clear `waiting_on`, and run your hooks. |
| `wb clean` | Remove worktrees whose plan is done or whose branch is merged, keeping any with work that would be lost. `--dry-run`, `--offline`. |
| `wb backup` | Push the workspace; the first time, create a private GitHub repo for it. |
| `wb cd [target]`, `wb root` | Jump to the root, `<repo>`, `<repo>/<worktree>`, or any workspace directory; print the root. |
| `wb config`, `wb template` | Show, set (`wb config set branch_prefix <you>`), and edit your config; list, inspect, create, and eject templates. |
| `wb doctor` | Check git, gh, PATH, shell integration, the agent skill, config, and the current workspace: its documents (frontmatter, broken links) and files that don't belong in it (secrets, large binaries). `--strict` for CI. |
| `wb skill install`, `wb skill show` | Install the Agent Skill that teaches coding agents to use `wb` (`--target`, `--project`); print it. |
| `wb help [command]` | Help for a command. `--all` prints every command's help at once, for reading or handing to an agent. |
| `wb <name>` | Run the plugin `wb-<name>` from your PATH. |

`wb wt` is short for `wb worktree`. Every command takes `-C <dir>` to run as if started there. `wb <command> --help` shows its options and examples.

## Configuration

Everything works without a config file. `wb config init` writes `~/.config/workbay/config.toml` with every setting commented out at its default, and `wb config edit` opens it. You can set your branch prefix, which files new worktrees copy from the main clone, how dependencies get installed, hooks that run after `wb init`, `wb worktree new`, `wb plan done`, and `wb clean`, and where `wb backup` creates repos. See [docs/configuration.md](docs/configuration.md).

## Templates and upgrades

The built-in `default` template has an agent-neutral core (`AGENTS.md`, README, notes, plans, layout) and a `claude` layer for Claude Code, on by default. `wb init my-project --without claude` leaves the layer out. `--with claude-sandbox` adds Claude Code's sandbox, so the agent's shell commands can't read your SSH keys or cloud credentials (see the [guide](docs/guide.md#optional-the-sandbox)).

To make it yours, create a template that inherits from the default and override only the files you need:

```sh
wb template new mine                 # ~/.config/workbay/templates/mine/
wb init my-project --template mine   # or set `template = "mine"` in your config
```

A template also defines the workspace's document types, like plans: where each type's documents live, how they're named, and the scaffold `wb new <type> "<title>"` starts from.

When the template changes, because you upgraded workbay or edited your own template, `wb upgrade` brings each workspace up to date. It overwrites files the template owns, merges `.claude/settings.json`, and never touches files the workspace owns, like `AGENTS.md`: the template's changes to those go to `.workbay/upgrade.diff` for you or an agent to fold in.

See [docs/templates.md](docs/templates.md) for writing templates and [docs/upgrades.md](docs/upgrades.md) for how upgrades decide what to change.

## Plugins

`wb <name> [args]` runs `wb-<name> [args]` from your PATH, the way `git` and `cargo` handle subcommands they don't know. Write plugins in any language. [`examples/plugins/wb-open`](examples/plugins/wb-open) is a short one to copy from, and [docs/plugins.md](docs/plugins.md) describes what plugins receive.

## Your tools

workbay doesn't integrate with any particular task tracker, wiki, notes app, or chat tool. Teams reach the same tools in different ways (an API, an MCP server, a CLI, or local files), so the default `AGENTS.md` has a Tools section for you, or your agent, to describe yours. The catch-up and wrap-up procedures in `AGENTS.md` (`/catchup` and `/wrap` in Claude Code) follow whatever that section says.

[`examples/tools/`](examples/tools/) has ready-to-paste entries for Linear, Jira, GitHub Issues, Notion, Obsidian, Confluence, Slack, and a plain Markdown task list, each for the ways you might reach it.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). To report a security problem, see [SECURITY.md](SECURITY.md). Releases are described in [RELEASING.md](RELEASING.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in workbay by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
