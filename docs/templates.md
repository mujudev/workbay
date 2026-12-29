# Writing templates

A template is the set of files `wb init` puts in a new workspace, plus the rules `wb upgrade` follows when the template changes. workbay ships one, `default`. Yours live in `~/.config/workbay/templates/<name>/` (or `templates/` next to the file `WORKBAY_CONFIG` names), and win over a built-in template with the same name.

## Start from the default

```sh
wb template new mine          # inherits everything from "default"
wb template show default      # see what you're inheriting
```

`wb template new` writes a `template.toml` with `extends = "default"` and an empty `files/` directory. Add a file there to add it to every workspace, or to replace the inherited file with the same path. For example, `files/AGENTS.md.jinja` (or a plain `files/AGENTS.md`) replaces the default `AGENTS.md`. You keep getting improvements to every file you didn't replace. If you replace `AGENTS.md`, keep its Session procedures sections ("Starting", "Catching up", "Wrapping up"): the Claude layer's `/catchup` and `/wrap` follow them, and `wb doctor` warns when they're missing.

To change everything, copy the whole template instead: `wb template eject default --as mine`. A copy doesn't get workbay's updates.

## Layout

```text
mine/
├── template.toml
├── files/               rendered into every workspace
├── layers/
│   └── <layer>/         rendered only when the layer is enabled
└── worktree/
    ├── files/           rendered into every new worktree
    └── layers/
        └── <layer>/     rendered into every new worktree when the layer is enabled
```

### Worktree files

Agents read instructions from the directory they start in. A worktree is a checkout of its own repo, so a session started inside one can miss the workspace's `AGENTS.md` and settings above it. Worktree files close that gap: `wb worktree new` renders them into each new worktree, and `wb upgrade` updates them in existing ones.

The default template's `claude` layer adds two: a `CLAUDE.local.md` that tells the agent where the workspace is and to read its `AGENTS.md`, and a `.claude/settings.local.json` with the workspace's permissions (and sandbox, with `claude-sandbox`) and hooks: `wb brief` when a session starts, and `wb plan check --hook` when it stops or compacts. A session started in a worktree doesn't read the workspace's `.claude/settings.json`, so without them it would run with none of the workspace's rules. Relative paths in the worktree file mean the worktree, so it also denies reading the workspace's `.env` files by absolute path, and pre-approves the workspace's `scripts/`, not the repo's. A layer for another agent can do the same with that agent's files.

Worktree files belong to workbay, not the repo:

- They're hidden from git through the main clone's `.git/info/exclude`, which all its worktrees share, so they never show up as changes or block `wb worktree rm`.
- A file the repo tracks is never overwritten; `wb worktree new` warns and skips it.
- They're never written through a symlink.
- Only worktrees under `worktrees/` get them, not ones you made elsewhere with `git worktree add`.
- Changes made in a worktree survive `wb upgrade`. workbay remembers what it last wrote (in the clone's `.git/workbay/`). A file nobody changed takes the template's new version. A JSON file merges like [`.claude/settings.json`](upgrades.md), so permissions Claude Code saves to `settings.local.json` stay. Any other file you changed is kept, with a warning; delete it to get the template's version. A file that's already there when the worktree is created, like a `settings.local.json` copied from the main clone, is treated the same way.

### File names

- A path component starting with `dot_` becomes a dot: `files/dot_gitignore` renders to `.gitignore`, and `layers/claude/dot_claude/settings.json.jinja` to `.claude/settings.json`. Dotfiles stored under their real names would be read by tools working on the template's own repo: git would apply a `.gitignore`, and agents would load a `CLAUDE.md`.
- A `.jinja` suffix marks a [MiniJinja](https://docs.rs/minijinja) template. It's rendered and the suffix is dropped. Files without it are copied byte for byte, so `{{` in a GitHub Actions workflow is safe.
- A `.jinja` file that renders to nothing (only whitespace) is left out. Wrap a whole file in `{% if ... %}` to make it conditional.
- Templates can't write `workbay.toml`, `.workbay/`, or `.git/`.

### Variables

| Variable | Value |
|---|---|
| `name` | The workspace name. |
| `branch_prefix` | In worktree files, the branch prefix of whoever creates the worktree (`""` if they have none of their own: the workspace's recorded one belongs to someone else); in workspace files, the one recorded when the workspace was created, so don't use it in files the workspace shares. |
| `layers` | The workspace's layers, e.g. `{% if "claude" in layers %}`. |
| `workbay_version` | The workbay version rendering the template. |
| anything in `[vars]` | From your config, or `wb init --var key=value`. |
| `workspace_root` | Worktree files only: the workspace's absolute path. |
| `repo`, `branch` | Worktree files only: the worktree's repo and branch (`""` when detached). |
| `worktree` | Worktree files only: the worktree's path in the workspace, like `worktrees/api/fix-login`. |
| `created_branch` | Worktree files only: the branch, when `wb worktree new` created it; `""` for a branch that already existed (a shared branch, or a pull request's), so settings can pre-approve pushing only branches the worktree owns. |

The `shell` filter quotes a value for a POSIX shell, for commands people or agents copy: `git push -u origin {{ created_branch | shell }}`.

An undefined variable is an error, so typos don't render as empty strings. Test optional ones with `{% if team is defined %}`.

A workspace keeps the variables it was created with (in `.workbay/state.toml`), so upgrades render the same way. Change one with `wb upgrade --var key=value`.

Blocks (`{% if %}`, `{% for %}`) on a line of their own don't leave a blank line behind. The newline right after any block tag is removed, so don't end a line of text with an inline tag: write `{% if x %}, more{% endif %}.` rather than ending the line at `{% endif %}`.

## template.toml

```toml
description = "What this template is for"

# Inherit another template's files, layers, and rules. A template of yours that extends
# its own name (e.g. a "default" that extends "default") inherits the built-in one.
extends = "default"

# Layers enabled when `wb init` doesn't say otherwise. Unset: inherited.
default_layers = ["claude"]

# Inherited files to leave out, as glob patterns on output paths.
exclude = ["scripts/.gitkeep"]

# One table per layer you add; its files go in layers/<name>/, and its worktree files in
# worktree/layers/<name>/.
[layers.codex]
description = "Codex: project config and prompts"

# One table per document type (see below). An inherited type changes only in the
# fields you set.
[types.research]
description = "What we found out, with the date and source"
dir = "notes/research"
file_name = "{date}-{slug}"
required = ["created"]
strict = false

# How `wb upgrade` treats files, as glob patterns on output paths. These add to the
# inherited rules. `*` stays within a directory; `**` crosses directories.
[upgrade]
managed = [".codex/prompts/**"]   # owned by the template: overwritten on upgrade
merge = []                        # JSON files merged three ways
init_only = []                    # created once, never touched again
```

Files that match no rule belong to the workspace. `wb upgrade` creates them if they're missing, and otherwise writes the template's changes to `.workbay/upgrade.diff` instead of touching them. That's right for files people edit, like `AGENTS.md`. Mark a file `managed` only if workspaces shouldn't edit it.

`merge` suits settings files where the template and the workspace both add entries. Objects merge key by key, and lists of plain values merge as sets: the template's additions and removals apply, and the workspace's own entries stay. Values both sides changed are left alone and reported in `upgrade.diff`.

## Document types

A document type is a kind of document the workspace keeps, like plans or research notes. `wb new <type> "<title>"` creates one, and `wb new --list` shows the workspace's types. Each `[types.<name>]` table sets:

| Field | Meaning |
|---|---|
| `dir` | Where its documents live, relative to the workspace root, outside `.git`, `.workbay`, `repos/`, and `worktrees/`. Each type has its own directory. |
| `file_name` | How new documents are named, without `.md`. `{date}` is today, `{slug}` comes from the title, and `{number}` counts up from the highest number in the directory (`0001`, `0002`, ...). It needs `{slug}` or `{number}`, and only fixed text can come before `{number}` (`adr-{number}-{slug}`, not `{date}-{number}`). Default: `{date}-{slug}`. |
| `required` | Frontmatter fields every document of the type needs, with a value. `wb doctor` warns about documents without them, or without frontmatter at all. |
| `strict` | Whether those gaps fail `wb doctor --strict`, for CI or a pre-commit hook. They're warnings otherwise. Default: `false`. |
| `description` | One line, shown by `wb new --list` and `wb template show`. |

The scaffold is always `<dir>/TEMPLATE.md` (or `TEMPLATE.md.jinja`), and the template must ship it under `files/`. A new document is a copy of the workspace's scaffold with the title in its first `# ` heading (and in `title:`, if the scaffold has that field), today's date in place of every `YYYY-MM-DD`, and `--task <url>` in `task:`.

The plan type always exists, in `notes/plans/`, because `wb plan` reads plans there. A template can change its scaffold, `file_name`, `required`, and `strict`, but not its directory. `wb plan new "<title>"` is the same as `wb new plan "<title>"`.

The scaffolds of the types a template declares (the default template declares `plan`, so templates that extend it do too) are managed: `wb upgrade` keeps each one in step with the template, adds the scaffolds of new types, and overwrites edits made in the workspace. To let workspaces edit a scaffold, list it under `init_only` (or another rule): a rule that matches a scaffold wins. A template that doesn't declare `[types.plan]` leaves `notes/plans/TEMPLATE.md` to the workspace, like any other file.

To leave out a type you inherit, exclude its scaffold: `exclude = ["notes/postmortems/**"]` drops the postmortem type along with its directory. The plan type can't be left out.

`wb init` and `wb upgrade` record the types in `.workbay/state.toml`, so `wb new` works in a clone of the workspace without the template installed. A workspace created before document types has only plans until its next `wb upgrade`.

## Sharing a template with your team

A template is a directory, so share it the way you share code: keep it in a git repo, and have each person clone it into their templates directory under the name workspaces use:

```sh
git clone git@github.com:acme/workbay-template.git ~/.config/workbay/templates/acme
```

A workspace records its template's name, so everyone who works in it needs that template to run `wb upgrade` (`wb doctor` says when it's missing, and where it looked). Pull the template repo to get its changes, then `wb upgrade` in each workspace. Commands other than `wb upgrade` and `wb init` don't need the template: a workspace keeps its document types in `.workbay/state.toml`.

## Trying a template

```sh
wb template show mine         # its files, each marked as its own, overriding, or inherited
cd "$(mktemp -d)" && wb init try --template mine --var team=core
```

Once workspaces use it, edit the template and run `wb upgrade --dry-run` in one of them to see exactly what would change.
