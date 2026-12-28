# Upgrades

A workspace starts as a rendering of a template. Templates change: a new workbay release improves the built-in one, or you edit your own. `wb upgrade` brings a workspace up to date with its template and keeps the edits you and your agents made.

```sh
wb upgrade --dry-run   # list the changes, and the diffs you'd reconcile by hand; write nothing
wb upgrade             # apply them
git diff               # review, then commit
```

`wb upgrade` doesn't commit. Review the changes and commit them yourself, with the `workspace:` prefix if you follow the default `AGENTS.md`.

## How it tells your edits from the template's changes

When workbay renders a workspace, it saves that rendering in `.workbay/baseline/`, and the template name, layers, and variables in `.workbay/state.toml`. Both are committed, so upgrades work from any clone of the workspace.

On upgrade, workbay renders the template again and compares three versions of each file:

- the baseline: what the template produced last time,
- the new rendering: what the template produces now,
- the workspace's copy: what's on disk, with your edits.

The difference between the baseline and the new rendering is the template's change. Whatever the workspace's copy has beyond the baseline is yours. After the upgrade, the new rendering becomes the baseline.

## What happens to each file

The template's `[upgrade]` rules sort files into four kinds. `wb template show <name>` lists a template's rules.

| Kind | In the default template | On upgrade |
|---|---|---|
| managed | `CLAUDE.md`, `.claude/commands/`, document type scaffolds like `notes/plans/TEMPLATE.md`, `.ignore`, `.gitkeep` files | Overwritten with the new version. Edits to these files don't survive an upgrade. |
| merge | `.claude/settings.json` | Merged as JSON. The template's additions and removals apply, and your own entries stay. |
| init-only | none | Created by `wb init`, then never touched again, even if you delete it. |
| owned | everything else, including `AGENTS.md` and `README.md` | Never overwritten. The template's changes go to `.workbay/upgrade.diff`. |

A template file that's missing from the workspace is created, whether it's new in the template or you deleted it, unless it's init-only. To get rid of a template file for good, leave it out of your template (see `exclude` in [templates.md](templates.md#templatetoml)). A file the template drops is never deleted: the upgrade lists it for review and notes it in `upgrade.diff`.

When the template starts managing a file the workspace already has (a new document type whose scaffold the workspace wrote first, say), the first upgrade doesn't overwrite it: it lists the file as "now managed" and puts your copy against the template's in `upgrade.diff`. The next upgrade overwrites it, so fold what you want to keep into your template first, or list the file under `init_only` there.

### Merged settings

`.claude/settings.json` is merged key by key:

- A value only the template changed takes the template's new value.
- A value only you changed keeps yours.
- Lists of plain values, like permission rules, merge as sets. If the template adds `Bash(just *)` and you added `Bash(mytool *)`, both end up in the list. If the template removes a rule you never touched, it goes.
- A value both sides changed keeps yours, and the template's change goes to `upgrade.diff`.

If the file isn't valid JSON, workbay treats it as owned and writes the template's change to `upgrade.diff`.

### upgrade.diff

Changes to owned files land in `.workbay/upgrade.diff` as unified diffs between the old and new template, with instructions at the top. Fold each change into the workspace's copy, keeping your own edits, then delete the file. `git apply --include=AGENTS.md .workbay/upgrade.diff` applies one file's change (all of them without `--include`); git refuses where your edits overlap the change, and those you bring in by hand. Sections that compare your own copy with the template's (a file with no baseline, or one the template has just started managing) are indented, so `git apply` skips them: applied, they'd replace your edits. A value in `.claude/settings.json` that both sides changed is shown as the three values (the template's old and new, and yours) for you to choose.

An owned file the workspace never edited (still exactly what the template last wrote) isn't left to you: the upgrade applies the template's new version and lists it as `updated   AGENTS.md (unedited)`. Changes to the template's document types are listed too (`type      meeting: strict false -> true`). The default `AGENTS.md` tells agents to do this, with your approval for changes to `AGENTS.md` and agent configuration.

Later upgrades append to the file rather than replace it, so nothing is lost if you upgrade twice before reconciling. While the file exists, `wb brief` and `wb doctor` remind you about it.

## Changing a workspace's setup

Layers: edit `layers` in `workbay.toml`, then run `wb upgrade`. Adding `"claude"` creates the Claude Code files. Removing a layer doesn't delete its files; the upgrade lists them for you to delete.

Worktree files: `wb upgrade` also updates the template's [worktree files](templates.md#worktree-files) in every worktree under `worktrees/`, and lists them as `worktree  <path>`. It skips any the repo tracks, merges JSON files, and keeps other files someone changed. A clone it can't read is skipped with a warning. A worktree created before a layer had worktree files gets them this way.

Variables: `wb upgrade --var key=value` changes a variable the workspace was created with and renders the template with the new value. Each file then follows its kind as above. For example, `wb upgrade --var branch_prefix=me` changes the prefix for future `wb worktree new` runs, merges the new `git push` permissions into `.claude/settings.json`, and puts the matching `AGENTS.md` change in `upgrade.diff`.

Template: `template` in `workbay.toml` names the template. Point it at another one and run `wb upgrade --dry-run` to see what would change. Files the two templates share are compared as usual; files only the old one had are listed for review.

## Splitting the decision log

Older workspaces kept decisions in one append-only file, `notes/decisions.md`. Now each decision is a file in `notes/decisions/`, made with `wb new decision "<title>"`. `wb upgrade` mentions it while the old log has entries, and `wb upgrade --split-decisions` moves them:

- Each `## YYYY-MM-DD: Title` entry becomes a decision file (`0001-title.md`, numbered after any decision files the workspace already has), built from the workspace's decision scaffold with `status: accepted`, the entry's date, and the entry's text as written. Headings in code blocks, like the log's example entry, are skipped. An entry without a date gets an empty `created:`, with a warning. Two entries that would get the same file name (with a template's `{slug}` pattern, say) get `-2`, `-3`, and so on.
- `notes/decisions.md` becomes a list of links to the new files, so links to it still lead somewhere. Text in the log that wasn't an entry, like your own introduction, stays below the list; the old template's own instructions don't.
- It's all or nothing, and it needs git to have the original: it refuses unless the workspace is a git repo and `notes/decisions.md` is committed with no changes. `--dry-run` shows the files it would write.

The first `wb upgrade` after the template dropped `notes/decisions.md` also notes it in `upgrade.diff`. Keep the file: the note says so, and points to `--split-decisions`.

## Workspaces without a baseline

A workspace created before workbay kept baselines, or one whose `.workbay/` was deleted, has nothing to compare against. `wb upgrade` then compares your files with the current template directly: managed files are overwritten, and every difference in an owned file goes to `upgrade.diff`, including your own edits. Expect a longer diff the first time. After that upgrade the baseline exists and later upgrades are precise.
