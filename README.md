# workbay

**`wb` sets up a workspace for each project you work on, for you and your coding agents.** A workspace is one directory holding the repos a project touches, a git worktree per task, plans and notes that outlive a chat session, and an `AGENTS.md` that tells every agent how you work.

```console
$ wb init billing-fix
$ wb repo add git@github.com:acme/billing-api.git --why "the service we're fixing"
$ wb wt new billing-api fix-rounding
$ wb plan new "Fix rounding in invoices"
$ wb status
REPO         BRANCH            PATH                                CHANGES  BEHIND/AHEAD  PR            PLAN
billing-api  main              repos/billing-api                   0        -0 +0         (main clone)  -
billing-api  you/fix-rounding  worktrees/billing-api/fix-rounding  2        no upstream   -             2026-12-08-fix-rounding-in-invoices.md (draft)
```

It works with any agent that reads `AGENTS.md`, and ships an optional Claude Code layer: permissions, a session-start briefing, and `/catchup` and `/wrap` commands. It doesn't assume a task tracker, wiki, or notes app; you describe yours in `AGENTS.md`.

## Install

```sh
# macOS and Linux, prebuilt binary
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/mujudev/workbay/releases/latest/download/workbay-installer.sh | sh

# Homebrew
brew install mujudev/tap/workbay

# From crates.io (needs Rust)
cargo install workbay --locked
```

workbay needs `git` 2.17 or newer. The [GitHub CLI](https://cli.github.com) (`gh`) is optional: pull request status, `wb wt new --pr`, and `wb backup` use it.

Then turn on shell integration, so `wb init`, `wb wt new`, and `wb cd` can move you to the directory they create, and add completions:

```sh
# ~/.zshrc (bash: same lines with "bash")
eval "$(wb shell-init zsh)"
source <(wb completions zsh)

# ~/.config/fish/config.fish
wb shell-init fish | source
wb completions fish | source
```

`wb doctor` checks the setup.

## Quick start

```sh
wb init my-project              # create ./my-project from the default template
cd my-project                   # automatic with shell integration
wb repo add <git-url> --why "what we need it for"
wb wt new <repo> <topic>        # a worktree on a new branch <prefix>/<topic>
wb plan new "What I'm doing"    # notes/plans/YYYY-MM-DD-what-im-doing.md
```

Then start your agent in the workspace. With Claude Code: `claude --agent engineer`. Fill in the Tools section of `AGENTS.md` so agents know how to reach your tracker, notes, and wiki.

## What's in a workspace

```text
my-project/
├── AGENTS.md            how agents work here: layout, worktrees, plans, testing, git
├── README.md            the human-facing summary
├── workbay.toml         the manifest: workspace name, template, and repos
├── repos/<repo>/        main clones, kept on the default branch (gitignored)
├── worktrees/<repo>/    one worktree per task (gitignored)
├── notes/
│   ├── decisions.md     append-only decision log
│   ├── plans/           one plan per task, YAML frontmatter that wb reads
│   └── references/      collected docs and links
├── scripts/             project helper scripts
├── .workbay/            template baseline, for `wb upgrade` (committed)
└── CLAUDE.md, .claude/  the Claude Code layer, if enabled
```

The workspace is its own git repo. Repos and worktrees inside it are gitignored and listed in `workbay.toml`, so `wb sync` can rebuild them anywhere, and `wb backup` can keep the workspace itself in a private GitHub repo.

Plans tie it together. A plan's frontmatter names the worktrees it uses, so `wb status` shows which plan owns which worktree, and several agents can work in one workspace without stepping on each other.

## Commands

| Command | What it does |
|---|---|
| `wb init [name]` | Create a workspace in `./name`, or turn the current directory into one. `--template`, `--with`/`--without <layer>`, `--var key=value`, `--backup`. |
| `wb upgrade` | Pull in template changes without losing your edits (see [Upgrades](#upgrades)). `--dry-run`. |
| `wb status` | Every clone and worktree: branch, uncommitted changes, ahead/behind, PR, owning plan. `--offline`, `--json`. |
| `wb brief` | A short offline snapshot for agent session-start hooks. |
| `wb sync [repo...]` | Clone missing repos; fetch the rest and fast-forward clean main clones. In parallel. |
| `wb repo add <url>` | Clone into `repos/` and record it in `workbay.toml`. `--name`, `--why`. |
| `wb repo ls`, `wb repo rm <name>` | List repos; remove one (refuses if work would be lost). |
| `wb wt new <repo> <branch>` | Create a worktree. New branches get your prefix; existing ones are checked out as is. `--pr <n>`, `--base <ref>`, `--install`. |
| `wb wt ls`, `wb wt rm <repo> <worktree>` | List worktrees; remove one (refuses with uncommitted or unpushed work unless `--force`). |
| `wb plan new "<title>"`, `wb plan ls` | Create a plan from `notes/plans/TEMPLATE.md`; list open plans. |
| `wb backup` | Push the workspace; the first time, create a private GitHub repo for it. |
| `wb cd [target]`, `wb root` | Jump to the root, `<repo>`, `<repo>/<worktree>`, or any workspace directory; print the root. |
| `wb config`, `wb template` | Show and edit your config; list, inspect, create, and eject templates. |
| `wb doctor` | Check git, gh, PATH, shell integration, config, and the current workspace. |
| `wb <name>` | Run the plugin `wb-<name>` from your PATH (see [Plugins](#plugins)). |

Every command takes `-C <dir>` to run as if started there, and `--help`.

## Configuration

Everything works without a config file. To change the defaults, run `wb config init` (or `wb config edit`) to write `~/.config/workbay/config.toml` with every setting commented out:

```toml
template = "default"            # template for `wb init`
layers = ["claude"]             # layers for new workspaces (default: the template's)
branch_prefix = "you"           # default: your GitHub login; "" for none

[vars]                          # extra variables for your templates
team = "platform"

[worktree]
copy = [".env", ".env.*"]       # gitignored files copied into new worktrees
install = "suggest"             # suggest | always | never
install_commands = [{ lockfile = "deno.lock", run = "deno install" }]

[hooks]
post_init = []                  # shell commands run after `wb init`
post_worktree = ["direnv allow"]

[backup]
visibility = "private"          # private | internal | public
```

`WORKBAY_CONFIG` points at a different config file, and `WORKBAY_BRANCH_PREFIX` overrides the branch prefix.

## Templates

The built-in `default` template has an agent-neutral core (`AGENTS.md`, README, notes, plans, layout) and a `claude` layer for Claude Code, on by default. `wb init my-project --without claude` leaves the layer out; adding `"claude"` to `layers` in `workbay.toml` and running `wb upgrade` adds it later.

To customize, create a template that inherits from the default and override only what you need:

```sh
wb template new mine                 # ~/.config/workbay/templates/mine/
wb template show mine                # its files, layers, and upgrade rules
wb init my-project --template mine   # or set `template = "mine"` in your config
```

Templates are directories of plain files, with [MiniJinja](https://docs.rs/minijinja) for the ones that need variables. See [docs/templates.md](docs/templates.md) for the format.

## Upgrades

When the template changes, because you upgraded workbay or edited your own template, `wb upgrade` brings each workspace up to date. It compares the rendering the workspace was built from (in `.workbay/baseline/`) with a fresh one, so it only acts on what the *template* changed:

- Files the template owns (like `CLAUDE.md` and `.claude/commands/`) are overwritten.
- `.claude/settings.json` is merged: the template's added and removed permissions apply, and yours stay.
- Files the workspace owns (like `AGENTS.md` and `README.md`) are never overwritten. The template's changes go to `.workbay/upgrade.diff` for you or an agent to fold in.

## Plugins

`wb <name> [args]` runs `wb-<name> [args]` from your PATH, the way `git` and `cargo` handle subcommands they don't know. Plugins get `WORKBAY_ROOT` (inside a workspace) and `WORKBAY_VERSION`. Write them in any language. [`examples/plugins/wb-open`](examples/plugins/wb-open) is a short one to copy from: `wb open` opens the pull request for the worktree you're in, or the repo's GitHub page.

## Your tools

workbay doesn't integrate with any particular task tracker, wiki, notes app, or chat tool. Teams reach the same tools in different ways (an API, an MCP server, a CLI, or local files), so the default `AGENTS.md` has a **Tools** section for you, or your agent, to describe yours. The Claude Code `/catchup` and `/wrap` commands follow whatever that section says.

[`examples/tools/`](examples/tools/) has ready-to-paste entries for Linear, Jira, GitHub Issues, Notion, Obsidian, Confluence, Slack, and a plain Markdown task list, each for the ways you might reach it (an MCP server, a CLI, an API, or local files).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Releases are described in [RELEASING.md](RELEASING.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in workbay by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
