# Plugins

`wb <name> [args]` runs a program called `wb-<name>` from your PATH, the way `git` and `cargo` run subcommands they don't have. A plugin can be a shell script, a Python script, a compiled binary, or anything else your system can execute.

## Writing one

1. Name it `wb-<name>`, for example `wb-open`.
2. Make it executable: `chmod +x wb-open`.
3. Put it in a directory on your PATH, like `~/.local/bin`.

`wb open --print` now runs `wb-open --print`. `wb doctor` lists the plugins it finds.

[`examples/plugins/wb-open`](../examples/plugins/wb-open) is a complete plugin to copy from. It opens the pull request for the worktree you're in, or the repo's GitHub page.

## What a plugin gets

- Every argument after the command name, unchanged.
- The same working directory as `wb`. With `wb -C <dir> <name>`, that's `<dir>`.
- These environment variables:

| Variable | Value |
|---|---|
| `WORKBAY_ROOT` | The workspace root, when you run it inside a workspace. Unset otherwise. |
| `WORKBAY_VERSION` | The version of workbay that ran the plugin. |

`wb` exits with the plugin's exit code.

Built-in commands come first: a plugin called `wb-status` never runs, because `wb status` is taken.

## Working with the workspace

Read what you need from the files: `workbay.toml` for the repos, `notes/plans/` for plans, `repos/<repo>/` and `worktrees/<repo>/<slug>/` for the code. For data that `wb` has already worked out, call it and read its JSON:

```sh
wb status --json --offline   # every clone and worktree, with branch, changes, and owning plan
wb repo ls --json            # the repos in workbay.toml, and whether each is cloned
wb worktree ls --json        # every worktree, with its branch and owning plan
wb plan ls --all --json      # every plan, with its frontmatter
wb plan show <plan> --json   # one plan: frontmatter, open steps, and its whole progress log
```

`wb` prints data to stdout and messages to stderr, so a plugin can capture one without the other.

Check that `WORKBAY_ROOT` is set before relying on it, and fail with a message that says what to do, as `wb-open` does:

```sh
[ -n "${WORKBAY_ROOT:-}" ] || { echo "wb open: run this inside a workbay workspace" >&2; exit 1; }
```
