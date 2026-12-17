# Developer tasks. Run `just` to list them, `just check` before pushing.
# Install `just` with `brew install just` or `cargo install just`.

# List the recipes.
default:
    @just --list

# One-time setup: git hooks, rebasing pulls, and the nightly rustfmt used for formatting.
setup:
    git config core.hooksPath .githooks
    git config pull.rebase true
    rustup toolchain install nightly --profile minimal --component rustfmt
    @echo "Also install: cargo-deny, typos, zizmor, and shellcheck (brew install cargo-deny typos-cli zizmor shellcheck)"

# Format the code (nightly rustfmt, for the Google style options in rustfmt.toml).
fmt:
    cargo +nightly fmt --all

# Fail if the code isn't formatted.
fmt-check:
    cargo +nightly fmt --all -- --check

# Clippy with every warning as an error.
lint:
    cargo clippy --all-targets --locked -- -D warnings

# Run the test suite.
test:
    cargo test --locked

# Check licenses, security advisories, and duplicate dependencies.
deny:
    cargo deny check

# Spell-check code and docs.
typos:
    typos

# Security checks for the GitHub workflows and Dependabot config (.github/zizmor.yml).
zizmor:
    zizmor --offline .

# Lint the shell scripts: git hooks, scripts/, and example plugins.
shellcheck:
    shellcheck scripts/*.sh .githooks/* examples/plugins/*

# Build the crate from the files it would publish, as `cargo publish` does. It uses its
# own target directory: sharing target/ can make a stale target/debug/wb look fresh.
package:
    cargo package --locked --allow-dirty --target-dir target/package-check

# Everything CI checks.
check: fmt-check lint test package deny typos zizmor shellcheck

# Review pending insta snapshot changes (needs `cargo install cargo-insta`).
snapshots:
    cargo insta review

# Regenerate the skill's command reference after changing help text.
skill-reference:
    cargo run --quiet -- help --all > skills/workbay/references/commands.md

# Install `wb` from this checkout into ~/.cargo/bin.
install:
    cargo install --path . --locked
