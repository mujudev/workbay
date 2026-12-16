# Releasing workbay

Releases are automated. You merge a pull request; CI does the rest. This page explains the moving parts, the one-time setup, and what to do when something goes wrong.

## How a release works

Three tools, each doing one job:

1. **[release-plz](https://release-plz.dev)** (`.github/workflows/release-plz.yml`, `release-plz.toml`). On every push to `main`, it opens or updates a pull request titled like "chore: release v0.2.0". That PR bumps `version` in `Cargo.toml` and adds the new section to `CHANGELOG.md`, both worked out from the commit messages since the last release:
   - below 1.0, while workbay is in beta: a breaking change (`feat!:`, or a `BREAKING CHANGE:` footer) bumps the minor version (0.1.0 → 0.2.0), and anything else bumps the patch version (0.1.0 → 0.1.1),
   - from 1.0: a breaking change bumps the major version (1.2.0 → 2.0.0), `feat:` the minor version (1.2.0 → 1.3.0), and anything else the patch version.

   You can edit the PR (reword the changelog, say) before merging.
2. When you **merge the release PR**, release-plz publishes the crate to **crates.io** (so `cargo install workbay` works) and pushes the git tag `v0.2.0`.
3. **[dist](https://opensource.axo.dev/cargo-dist/)** (`.github/workflows/release.yml`, `dist-workspace.toml`) runs on that tag. It builds `wb` for macOS (Apple Silicon and Intel) and Linux (arm64, x86_64, and a static x86_64 build), creates the **GitHub Release** with the binaries, checksums, and the `curl | sh` installer, and pushes an updated formula to the **Homebrew tap**.

Nothing is published from an ordinary push: only merging a release PR releases.

## One-time setup

Do these once, in order. Steps 1–4 work while the repo is private; publish only once it's public, and lock it down (step 6) right after.

### 1. crates.io

1. Sign in at [crates.io](https://crates.io) with GitHub and verify your email (Account Settings).
2. Under Account Settings → API Tokens, create a token with the **publish-new** and **publish-update** scopes, expiring in 30 days. It only has to last until the first release; after that, [trusted publishing](#trusted-publishing) replaces it. If it expires first, create another the same way.
3. Save it as a repository secret named `CARGO_REGISTRY_TOKEN`:

   ```sh
   gh secret set CARGO_REGISTRY_TOKEN --repo mujudev/workbay
   ```

### 2. A token for release-plz

Pushes made with GitHub's built-in `GITHUB_TOKEN` don't start other workflows, so CI wouldn't run on the release PR, and the tag wouldn't start the binary build. release-plz uses a personal access token instead.

1. Create a [fine-grained personal access token](https://github.com/settings/personal-access-tokens/new): resource owner `mujudev`, repository access **only** `mujudev/workbay`, permissions **Contents: read and write** and **Pull requests: read and write**. Give it an expiry and a calendar reminder.
2. Save it:

   ```sh
   gh secret set RELEASE_PLZ_TOKEN --repo mujudev/workbay
   ```

Release PRs and their commits will show your account as the author.

### 3. The Homebrew tap

Homebrew installs third-party formulas from "tap" repos named `homebrew-<something>`.

1. Create a public repo `mujudev/homebrew-tap` with a README:

   ```sh
   gh repo create mujudev/homebrew-tap --public --add-readme --description "Homebrew formulas"
   ```

2. Create another fine-grained token, limited to `mujudev/homebrew-tap`, with **Contents: read and write**, and save it on the workbay repo:

   ```sh
   gh secret set HOMEBREW_TAP_TOKEN --repo mujudev/workbay
   ```

### 4. Turn releases on

The release-plz workflow does nothing until this repository variable is set:

```sh
gh variable set RELEASES_ENABLED --body true --repo mujudev/workbay
```

Unset it (`gh variable delete RELEASES_ENABLED`) to pause releases.

### 5. Go public

Make the repo public before the first release. The curl installer downloads from GitHub Releases, and Homebrew can't fetch from a private repo:

```sh
gh repo edit mujudev/workbay --visibility public --accept-visibility-change-consequences
```

### 6. Lock it down

Right after the repo goes public, apply the repository settings that keep CI and releases in maintainers' hands:

```sh
scripts/configure-github.sh
```

It makes pull requests from forks wait for a maintainer's approval before any workflow runs, allows only pinned, listed actions, protects `main` and every tag with rulesets (the release workflow starts on any tag with a version number in it), creates a `release` environment that only `main` can use, and turns on Dependabot alerts, secret scanning, and private vulnerability reporting. The comment at the top of the script lists every setting. It's safe to run again; do so after adding an action to a workflow.

Then check **Settings → Rules → Rulesets**, **Settings → Environments**, and **Settings → Actions → General** on GitHub to confirm.

## Making a release

1. Merge features and fixes to `main` as usual, with [Conventional Commit](CONTRIBUTING.md#commit-messages) messages.
2. Open the release PR that release-plz keeps up to date. Check the version and the changelog. Edit if needed.
3. Merge it.
4. Watch the "Release-plz" and then the "Release" workflows on the Actions tab. When both finish:
   - [crates.io/crates/workbay](https://crates.io/crates/workbay) shows the new version,
   - the GitHub Release has the binaries and `workbay-installer.sh`, and `gh attestation verify <archive> --repo mujudev/workbay` passes for a downloaded archive,
   - `mujudev/homebrew-tap` has an updated `Formula/workbay.rb`.
5. Smoke-test an install:

   ```sh
   brew update && brew upgrade mujudev/tap/workbay && wb --version
   ```

### The first release

The first release is 0.1.0, the version already in `Cargo.toml`. Since the crate isn't on crates.io yet, release-plz should open a release PR for 0.1.0 with the changelog so far; merge it as above. If no release PR appears after the next push to `main` (and the workflow ran without errors), release 0.1.0 by hand once; later releases go through release PRs:

```sh
cargo publish                          # uses your local crates.io login: `cargo login` first
git tag v0.1.0 && git push origin v0.1.0  # starts the binary release
```

### Leaving beta

workbay stays below 1.0 until its commands, flags, `--json` output, config format, and template layout are settled; the README says so. To release 1.0.0, edit the release PR before merging it: set `version` in `Cargo.toml` to `1.0.0`, run `cargo check` to update `Cargo.lock`, change the version heading in `CHANGELOG.md`, and push to the PR's branch. After 1.0, every breaking change means a new major version, so make them rarely, and update the README's status line.

### Trusted publishing

crates.io won't accept a crate's first version through [trusted publishing](https://crates.io/docs/trusted-publishing), so 0.1.0 goes out with `CARGO_REGISTRY_TOKEN`. Switch right after, so no long-lived crates.io token is stored anywhere: GitHub vouches for each run of the release workflow, and crates.io gives that run a token that expires after 30 minutes. The run must also be in the `release` environment, which `scripts/configure-github.sh` creates and limits to `main`.

1. On crates.io, open the crate's **Settings → Trusted Publishing**, choose **Add → GitHub**, and enter owner `mujudev`, repository `workbay`, workflow filename `release-plz.yml`, and environment `release`.
2. In a pull request, edit the `release-plz-release` job in `.github/workflows/release-plz.yml`: add `environment: release`, add `id-token: write` to its `permissions`, and delete its `CARGO_REGISTRY_TOKEN` line. Without that line, release-plz asks crates.io for a token itself. Merge it, and check that the next release publishes.
3. Delete the secret, and revoke the token under crates.io → Account Settings → API Tokens if it hasn't expired:

   ```sh
   gh secret delete CARGO_REGISTRY_TOKEN --repo mujudev/workbay
   ```

crates.io only trusts the workflow file and environment it was given, so renaming either breaks publishing until you update the setting there.

## When something goes wrong

- **A job fails at "Set up job" with "actions … are not allowed".** An action, or an action that one of ours calls, isn't in the allowed list. This happens when Dependabot updates a composite action such as `release-plz/action` and the new version calls another action. Add it to the list in `scripts/configure-github.sh`, run the script, and rerun the failed jobs.
- **No release PR appears.** Check that `RELEASES_ENABLED` is `true` and that the Release-plz workflow ran. A run that fails at "Run release-plz" usually means `RELEASE_PLZ_TOKEN` is missing or expired.
- **crates.io publish failed.** The token is missing, expired, or lacks a scope. With trusted publishing, check that the `release-plz-release` job has `environment: release` and `id-token: write`, and that the crates.io setting names `release-plz.yml` and `release`. Fix it and rerun the failed job. If the version did get published, don't try to publish it again: crates.io versions can't be overwritten, only [yanked](https://doc.rust-lang.org/cargo/commands/cargo-yank.html). Release the fix as the next version.
- **The tag was pushed but no "Release" workflow ran.** The tag was pushed with `GITHUB_TOKEN`; check `RELEASE_PLZ_TOKEN`. To run the release for an existing tag, delete the tag's GitHub Release if one exists, then push the tag again: `git push origin :refs/tags/v0.2.0 && git push origin v0.2.0`.
- **A build target failed.** Rerun the failed jobs from the Actions tab. The GitHub Release is only published when every build succeeds.
- **Homebrew wasn't updated.** Check `HOMEBREW_TAP_TOKEN` and that `mujudev/homebrew-tap` exists.

## Changing the release setup

- Targets, installers, and the tap are in `dist-workspace.toml`. After editing it, run `dist generate` to regenerate `.github/workflows/release.yml`, and commit both. Don't edit `release.yml` by hand: `dist` checks that it matches its config.
- The actions `release.yml` uses are pinned to commits in `[dist.github-action-commits]` in `dist-workspace.toml`. Dependabot updates the pins in the other workflows but skips `release.yml`; update these by hand when you upgrade dist, then run `dist generate`.
- The release workflow runs only for version tags (`pr-run-mode = "skip"`), so a pull request never starts it. Run `dist plan` locally to check a change to the release setup.
- Upgrading dist: `brew upgrade cargo-dist`, set `cargo-dist-version` in `dist-workspace.toml`, run `dist generate`. zizmor's exceptions for `release.yml` (`.github/zizmor.yml`) were reviewed for one dist version; check the new workflow with `zizmor --no-config .github/workflows/release.yml`.
- Check what a release would build without releasing: `dist plan`.
