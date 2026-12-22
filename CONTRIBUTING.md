# Contributing to workbay

## Setup

You need:

- [Rust](https://rustup.rs) (stable; the version in `rust-version` in Cargo.toml or newer)
- [just](https://github.com/casey/just), the task runner: `brew install just`
- [cargo-deny](https://github.com/EmbarkStudios/cargo-deny), [typos](https://github.com/crate-ci/typos), [zizmor](https://docs.zizmor.sh), and [ShellCheck](https://www.shellcheck.net): `brew install cargo-deny typos-cli zizmor shellcheck`
- Optional: [cargo-insta](https://insta.rs/docs/cli/), to review snapshot changes: `cargo install cargo-insta`

Then, once per clone:

```sh
just setup
```

That installs nightly rustfmt (formatting only; everything else builds on stable), makes `git pull` rebase instead of merge, and turns on the git hooks in `.githooks/`:

- **commit-msg** rejects messages that aren't [Conventional Commits](#commit-messages).
- **pre-commit** checks formatting and runs clippy.
- **pre-push** runs everything CI runs (`just check`).

## Everyday commands

```sh
just            # list recipes
just fmt        # format
just check      # what CI runs: fmt-check, lint, test, package, deny, typos, zizmor, shellcheck
just test       # tests only
cargo run -- status        # run wb from the checkout
just install    # install this checkout's wb into ~/.cargo/bin
```

## Code style

workbay follows the [Google Rust style guide](https://google.github.io/styleguide/rustguide.html). rustfmt and clippy (pedantic, with warnings as errors) enforce most of it. In review, look for what tools can't check:

- **Imports:** one `use` per module (rustfmt merges them). Types and traits are imported unqualified; functions are called through their module (`fs::write`, not a bare `write`). Import traits inside the function that uses them unless the file uses them throughout. No glob imports outside `use super::*` in tests.
- **Errors:** `Result` with `anyhow::Context` for anything that can fail at runtime, with messages that say what failed and what to do about it. `panic!` (via `expect`) only for violated invariants, and `expect` over `unwrap`.
- **Types:** prefer an `enum` to a `bool` parameter whose meaning isn't obvious at the call site (`git::Force::Yes`, not `true`). Take `&str`, `&[T]`, and `&Path` rather than owned or boxed types.
- **Traits:** only for generics or `dyn`, not to organize code.
- **Iterators:** keep chains short; a `for` loop is often clearer.
- **Output:** results go to stdout (paths, tables, JSON); notes, warnings, and errors go to stderr through `ui`, so scripts and the shell integration can read stdout.
- **Untrusted input:** a workspace may be someone else's repo, so everything in it (`workbay.toml`, `.workbay/`, plans, symlinks) is untrusted. Validate names before they become paths, put `--` before positional arguments to `git`, and check paths with `workspace::reject_symlinks` before reading or writing workspace files.
- **Comments:** doc comments say what a reader can't see from the name and signature: invariants, ordering, what `None` or `false` means, and why. Don't restate the code.

## Project layout

```text
src/
├── main.rs            argument parsing and dispatch
├── cli.rs             every command, flag, and its help text
├── commands/          one module per command
├── config.rs          ~/.config/workbay/config.toml
├── workspace.rs       finding the workspace and its layout
├── manifest.rs        workbay.toml (edited in place, comments kept)
├── state.rs           .workbay/: template baseline and variables
├── template.rs        loading, inheriting, and rendering templates
├── json_merge.rs      three-way JSON merge for `wb upgrade`
├── plans.rs           plan frontmatter
├── git.rs, github.rs  git and gh, run as programs
└── ...
templates/default/     the built-in template, embedded in the binary
skills/workbay/        the Agent Skill, embedded too; its reference is `wb help --all`
tests/                 integration tests that run the real binary
docs/                  user documentation beyond the README
examples/              AGENTS.md Tools snippets and an example plugin
scripts/               the commit-message check, and the GitHub settings script
```

## Tests

- Unit tests live next to the code (`#[cfg(test)] mod tests`) and cover pure logic: parsing, merging, classifying.
- Integration tests in `tests/` run the real `wb` binary and cover everything a user can see. Add one for every user-visible behavior.
- For a bug, write the failing test first.
- `tests/help.rs` snapshots the `--help` of every command in `wb help --all`. After changing help text in `src/cli.rs`, run `just snapshots` (or `INSTA_UPDATE=always cargo test --test help`) and review the change to `tests/snapshots/` like any other diff. Then run `just skill-reference`: the Agent Skill's `skills/workbay/references/commands.md` is the output of `wb help --all`, and a test fails when it's out of date.

Every integration test meets these criteria:

- **Isolated.** It runs through `Env` (`tests/support/mod.rs`): its own temporary directory, home, config, and git identity, with local bare repos as remotes. It never touches the network, your config, or a real GitHub login. Outside tools are faked: `Env::fake_gh` for GitHub, `Env::script` for anything else on `PATH`.
- **Black box.** It asserts what a user sees: the exit status, stdout (data), stderr (messages), files, and git state. Use `--json` output when the structure matters.
- **One behavior.** Its name is a sentence about that behavior (`clean_finds_merged_branches_after_the_remote_deleted_them`, not `test_clean_2`). Steps in one test are fine when each builds on the one before; unrelated error cases get their own test.
- **Proves the negative.** After a refusal or a dry run, it checks that nothing changed.
- **Fails clearly.** One condition per assertion, with the actual value in the message (`assert!(text.contains(x), "{text}")`). Match whole lines or distinctive paths, not short words that can appear elsewhere ("moved" is in "removed").
- **Deterministic.** No sleeps, no wall-clock dates, no dependence on test order. A check that can't run says so (`SKIPPED: ...` on stderr) instead of passing silently.
- **Shared setup.** Helpers used by more than one file belong in `tests/support/`.

Security rules (names validated before they become paths, `--` before git arguments, no reading or writing through symlinks) each get a test that tries to break them. Tests assume a Unix system: workbay doesn't support Windows yet.

## Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org): `type(optional scope): summary`, under 100 characters. The type decides the next version and the changelog section:

| Type | Use for | Version bump (before 1.0) |
|---|---|---|
| `feat` | A user-visible feature | patch (0.1.0 → 0.1.1) |
| `fix` | A user-visible bug fix | patch (0.1.0 → 0.1.1) |
| `perf` | Faster, same behavior | patch |
| `docs`, `test`, `refactor`, `style`, `build`, `ci`, `chore` | Everything else | patch, and left out of the changelog where it doesn't matter to users |

Add `!` after the type (`feat!: ...`), or a `BREAKING CHANGE:` footer, for changes that break existing commands, flags, `--json` output, workspaces, configs, or templates. Before 1.0, that bumps the minor version (0.1.0 → 0.2.0). From 1.0, it bumps the major version, and `feat` bumps the minor.

## Pull requests

CI runs formatting, clippy, tests on Linux and macOS, the minimum Rust version, a packaging check, cargo-deny, spelling, zizmor (workflow security), ShellCheck, and a commit-message check. On a pull request from a fork, CI waits until a maintainer approves the run. Keep PRs to one change; a PR's commits should each pass `just check`.

`main` has a linear history. Pull requests are merged by rebasing, so each of your commits lands on `main` as you wrote it, message included. To catch up with `main`, rebase your branch (`git pull --rebase origin main`) rather than merging `main` into it; CI fails a pull request that contains merge commits.

Report security problems privately, as [SECURITY.md](SECURITY.md) describes, not in a pull request or issue.
