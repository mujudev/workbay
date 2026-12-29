# Configuration

workbay works without a config file. When you want to change a default, your config lives at `~/.config/workbay/config.toml` (or `$XDG_CONFIG_HOME/workbay/config.toml` when `XDG_CONFIG_HOME` is set).

```sh
wb config init    # write a starter file with every setting commented out at its default
wb config edit    # open it in $VISUAL or $EDITOR (creating it first if needed)
wb config show    # print the settings in effect: your file plus the defaults
wb config path    # print where the file is
```

An unknown key is an error, so a typo doesn't silently do nothing. `wb doctor` reports a config file that doesn't load.

## The whole file

Every setting, with its default:

```toml
template = "default"        # template for `wb init` when --template isn't given (`wb config set template <name>`)
# layers = ["claude"]       # layers for new workspaces; unset means the template's defaults
# branch_prefix = "you"     # unset means your GitHub login; "" means no prefix

[vars]                      # extra variables for your own templates
# team = "platform"

[worktree]
copy = [".env", ".env.*"]   # gitignored files copied into new worktrees
copy_depth = 3              # how many directory levels deep to look for them
install = "suggest"         # suggest | always | never
install_commands = []       # checked before the built-in list

[hooks]
post_init = []              # shell commands run after `wb init`
post_repo_new = []          # shell commands run after `wb repo new`
post_worktree = []          # shell commands run after `wb worktree new`
post_plan_done = []         # shell commands run after `wb plan done`
post_clean = []             # shell commands run after `wb clean` removes worktrees

[plans]
idle_days = 7               # days without activity before an active plan shows as idle; 0 = never

[backup]
# owner = "your-org"        # unset means your GitHub login
visibility = "private"      # private | internal | public
```

## New workspaces

`template` picks the template `wb init` uses, and `layers` picks which of its layers to render. Leave `layers` unset to get the template's own defaults; for the built-in template that's `["claude"]`. Set `layers = ["claude", "claude-sandbox"]` to also run Claude Code's shell commands in its sandbox (see the [guide](guide.md#optional-the-sandbox)). `wb init --template`, `--with`, and `--without` override both for one workspace. `wb template ls` lists the templates you have.

`[vars]` sets variables for your own templates, available as `{{ team }}` and so on. `wb init --var key=value` sets or overrides one for a single workspace. See [templates.md](templates.md#variables).

## Branch names

`wb worktree new <repo> <topic>` names a new branch `<prefix>/<topic>`. The prefix comes from, in order:

1. the `WORKBAY_BRANCH_PREFIX` environment variable,
2. `branch_prefix` in your config,
3. your GitHub login, if `gh` is installed and logged in. wb remembers the last login gh reported (in `github-login`, in the config directory), for when gh can't answer: offline, or in a sandbox without its credentials.

The prefix is yours, not the workspace's: in a workspace someone else created, your branches still get your prefix (`wb config set branch_prefix <you>` sets it). Without one, in a workspace whose branches are prefixed, `wb worktree new` won't create a branch until you set yours (checking out an existing branch still works), and `wb doctor` warns; the workspace's recorded prefix belongs to whoever created it, so wb never borrows it. `wb doctor` shows the prefix new branches get, and where it comes from. Set `branch_prefix = ""` for no prefix. A prefix can use letters, digits, `-`, `_`, `.`, and `/`. Changing it never renames existing branches.

Workspace files shared through git (`AGENTS.md`, `.claude/settings.json`) don't contain anyone's prefix. The files `wb worktree new` writes into a worktree are per machine, so the Claude Code layer's `.claude/settings.local.json` there pre-approves pushing your own `<prefix>/*` branches (if you have a prefix of your own) and the branch `wb worktree new` created for the worktree, but not a shared branch or someone's pull request it checked out as is. A session started at the workspace root reads only the shared settings, so it asks before each push.

Existing branches never get a prefix: `wb worktree new api feature/search` checks out `feature/search` if it exists locally or on `origin`.

## New worktrees

A fresh worktree doesn't have the gitignored files from the main clone, like `.env`. `wb worktree new` copies the ones that match `worktree.copy`:

- The patterns match file names, not paths. `.env.*` matches `.env.local` in any directory.
- It looks `copy_depth` levels deep (the repo root is level 1) and skips `.git` and `node_modules`.
- It copies only files git ignores, and never overwrites a file the worktree already has.

Set `copy = []` to turn copying off.

Then it looks for a lockfile at the root of the new worktree and picks the matching install command. With `install = "suggest"` it prints the command; with `"always"` it runs it; with `"never"` it stays quiet. `wb worktree new --install` and `--no-install` override the setting for one worktree.

`install_commands` adds your own rules, checked before the built-in ones. The first rule whose lockfile exists wins:

```toml
[worktree]
install_commands = [
  { lockfile = "deno.lock", run = "deno install" },
  { lockfile = "package-lock.json", run = "npm ci" },   # replaces the built-in npm rule
]
```

The built-in rules, in order:

| Lockfile | Command |
|---|---|
| `pnpm-lock.yaml` | `pnpm install` |
| `bun.lockb`, `bun.lock` | `bun install` |
| `yarn.lock` | `yarn install` |
| `package-lock.json` | `npm install` |
| `uv.lock` | `uv sync` |
| `poetry.lock` | `poetry install` |
| `Pipfile.lock` | `pipenv install` |
| `Cargo.lock` | `cargo fetch` |
| `go.sum` | `go mod download` |
| `Gemfile.lock` | `bundle install` |
| `mix.lock` | `mix deps.get` |
| `composer.lock` | `composer install` |

Install commands run with `sh -c` in the new worktree.

## Hooks

Hooks are shell commands that run after workbay creates, finishes, or removes something. Each runs with `sh -c`; a failing hook prints a warning and doesn't undo anything.

| Hook | Runs in | Environment |
|---|---|---|
| `post_init` | the new workspace, after `wb init` | `WORKBAY_ROOT`, `WORKBAY_NAME` |
| `post_repo_new` | the new repo, after `wb repo new` | `WORKBAY_ROOT`, `WORKBAY_NAME`, `WORKBAY_REPO` |
| `post_worktree` | the new worktree, after `wb worktree new` | `WORKBAY_ROOT`, `WORKBAY_NAME`, `WORKBAY_REPO`, `WORKBAY_BRANCH`, `WORKBAY_WORKTREE` |
| `post_plan_done` | the workspace root, after `wb plan done` | `WORKBAY_ROOT`, `WORKBAY_NAME`, `WORKBAY_PLAN` (like `notes/plans/2026-01-02-fix.md`), `WORKBAY_PLAN_STATUS` (`done` or `abandoned`) |
| `post_clean` | the workspace root, after `wb clean` removes at least one worktree | `WORKBAY_ROOT`, `WORKBAY_NAME`, `WORKBAY_REMOVED` (the removed worktrees' paths, one per line) |

```toml
[hooks]
post_init = ["code \"$WORKBAY_ROOT\""]
post_worktree = ["direnv allow", "echo \"ready: $WORKBAY_BRANCH\""]
post_plan_done = ["git add \"$WORKBAY_PLAN\" && git commit -m \"plan: $WORKBAY_PLAN_STATUS\" -- \"$WORKBAY_PLAN\""]
```

Hooks come only from your own config. A workspace can't add any.

## Plans

`wb status --by-plan` and `wb brief` show an active plan as idle when it has had no progress log entry, `updated` date, or commit in its worktrees for `plans.idle_days` days (default 7). Set it to 0 to turn that off.

## Backups

`wb backup` pushes the workspace to its `origin` remote. The first time, when there's no remote, it creates a GitHub repo with `gh` under `backup.owner` (default: your login) with `backup.visibility` (default: private), and pushes to it. The repo is named after the workspace unless you pass `--name`.

## Environment variables

| Variable | Effect |
|---|---|
| `WORKBAY_CONFIG` | Use this config file instead. Your templates are then in `templates/` next to it. |
| `XDG_CONFIG_HOME` | The config directory's parent, if it's an absolute path. |
| `WORKBAY_BRANCH_PREFIX` | The branch prefix, over everything else. |
| `WORKBAY_AUTHOR` | The author `wb plan note` and `wb plan done` write in log entries when there's no `--author` (default: git's `user.name`). The Claude Code layer sets it to `claude`. |
| `VISUAL`, `EDITOR` | The editor `wb config edit` opens (default: `vi`). |
