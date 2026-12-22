# workbay: guide for coding agents

workbay is a Rust CLI (`wb`) that scaffolds and manages multi-repo workspaces for people and their coding agents. Read README.md for what it does and CONTRIBUTING.md for how we work. This file is the short version for agents.

## Commands

- `just check`: everything CI runs. Run it before you say a change is done.
- `just fmt`: format (needs nightly rustfmt: `rustup toolchain install nightly --component rustfmt`).
- `cargo test <name>`: one test. `cargo run -- <args>`: run `wb` from the checkout.

## Rules

- Follow the [Google Rust style guide](https://google.github.io/styleguide/rustguide.html); CONTRIBUTING.md lists the rules tools don't enforce. clippy runs pedantic with warnings as errors.
- Every user-visible behavior gets an integration test in `tests/` that meets the criteria in CONTRIBUTING.md's Tests section (isolated through `tests/support/mod.rs`, black box, one behavior, deterministic). Bug fixes start with a failing test. Tests never touch the network: use local bare repos (`Env::upstream`) and `Env::fake_gh`.
- Help text lives in `src/cli.rs` and is snapshotted by `tests/help.rs`. After changing it, run `INSTA_UPDATE=always cargo test --test help` and check the diff in `tests/snapshots/`, then `just skill-reference` to regenerate the skill's command reference.
- Workspace contents are untrusted (a workspace can be someone else's repo): validate names before they become paths, put `--` before positional `git` arguments, and call `workspace::reject_symlinks` before reading or writing workspace files.
- Data goes to stdout; notes, warnings, and errors go to stderr through `src/ui.rs`.
- Error messages say what failed and what the user can do about it.
- Nothing user- or company-specific: no hardcoded paths, accounts, trackers, or tools. Make it configurable (`src/config.rs`) or leave it to the template's `AGENTS.md`.
- The built-in template is in `templates/default/`. Its dotfiles use `dot_` names and rendered files end in `.jinja` (see docs/templates.md), so nothing in it is picked up as configuration for this repo.
- Commit messages are Conventional Commits (`feat:`, `fix:`, `docs:`, ...); they drive versioning and the changelog. Don't bump versions or edit CHANGELOG.md by hand: release-plz does (RELEASING.md).
- Changing `dist-workspace.toml` means running `dist generate` and committing `.github/workflows/release.yml` with it.
- Workflows pin third-party actions to a commit SHA with the version in a comment. A new action also goes in the allowed list in `scripts/configure-github.sh`, and so do the actions it calls if it's a composite action (the `uses:` lines in its `action.yml`). A new CI job goes in the `needs` list of the `CI passed` job in `ci.yml`, the only check `main` requires. Fix what zizmor flags; an exception goes in `.github/zizmor.yml` with the reason.
- The Agent Skill in `skills/workbay/SKILL.md` teaches agents to use `wb`. When a change affects what it says (commands, flags, rules, layout), update it, and keep it short: it's read into agents' context.
- Comments say what the code can't: invariants, ordering, and why. Don't add doc comments that restate a function's name.
- `examples/plugins/` scripts are tested in `tests/repos.rs` and linted with ShellCheck; keep both passing when you change them.
