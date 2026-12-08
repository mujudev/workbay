# Writing templates

A template is the set of files `wb init` puts in a new workspace, plus the rules `wb upgrade` follows when the template changes. workbay ships one, `default`. Yours live in `~/.config/workbay/templates/<name>/` (or `templates/` next to the file `WORKBAY_CONFIG` names), and win over a built-in template with the same name.

## Start from the default

```sh
wb template new mine          # inherits everything from "default"
wb template show default      # see what you're inheriting
```

`wb template new` writes a `template.toml` with `extends = "default"` and an empty `files/` directory. Add a file there to add it to every workspace, or to replace the inherited file with the same path. For example, `files/AGENTS.md.jinja` replaces the default `AGENTS.md`. You keep getting improvements to every file you didn't replace.

To change everything, copy the whole template instead: `wb template eject default --as mine`. A copy doesn't get workbay's updates.

## Layout

```text
mine/
├── template.toml
├── files/               rendered into every workspace
└── layers/
    └── <layer>/         rendered only when the layer is enabled
```

### File names

- A path component starting with `dot_` becomes a dot: `files/dot_gitignore` renders to `.gitignore`, and `layers/claude/dot_claude/settings.json.jinja` to `.claude/settings.json`. Dotfiles stored under their real names would be read by tools working on the template's own repo: git would apply a `.gitignore`, and agents would load a `CLAUDE.md`.
- A `.jinja` suffix marks a [MiniJinja](https://docs.rs/minijinja) template. It's rendered and the suffix is dropped. Files without it are copied byte for byte, so `{{` in a GitHub Actions workflow is safe.
- A `.jinja` file that renders to nothing (only whitespace) is left out. Wrap a whole file in `{% if ... %}` to make it conditional.
- Templates can't write `workbay.toml`, `.workbay/`, or `.git/`.

### Variables

| Variable | Value |
|---|---|
| `name` | The workspace name. |
| `branch_prefix` | The branch prefix, or `""` if there is none. |
| `layers` | The enabled layers, e.g. `{% if "claude" in layers %}`. |
| `workbay_version` | The workbay version rendering the template. |
| anything in `[vars]` | From your config, or `wb init --var key=value`. |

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

# One table per layer you add; its files go in layers/<name>/.
[layers.codex]
description = "Codex: project config and prompts"

# How `wb upgrade` treats files, as glob patterns on output paths. These add to the
# inherited rules. `*` stays within a directory; `**` crosses directories.
[upgrade]
managed = [".codex/prompts/**"]   # owned by the template: overwritten on upgrade
merge = []                        # JSON files merged three ways
init_only = []                    # created once, never touched again
```

Files that match no rule belong to the workspace. `wb upgrade` creates them if they're missing, and otherwise writes the template's changes to `.workbay/upgrade.diff` instead of touching them. That's right for files people edit, like `AGENTS.md`. Mark a file `managed` only if workspaces shouldn't edit it.

`merge` suits settings files where the template and the workspace both add entries. Objects merge key by key, and lists of plain values merge as sets: the template's additions and removals apply, and the workspace's own entries stay. Values both sides changed are left alone and reported in `upgrade.diff`.

## Trying a template

```sh
wb template show mine
cd "$(mktemp -d)" && wb init try --template mine --var team=core
```

Once workspaces use it, edit the template and run `wb upgrade --dry-run` in one of them to see exactly what would change.
