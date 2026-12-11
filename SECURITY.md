# Security policy

## Reporting a vulnerability

Please don't report security problems in public issues. Report them privately through GitHub instead: on the repository's **Security** tab, choose **Report a vulnerability**. If that isn't available to you, open an issue that asks a maintainer to contact you, without any details.

Include what you found, how to reproduce it, and the workbay version (`wb --version`). You'll get a reply within a week. Once there's a fix, it goes out in a release, and the advisory credits you unless you'd rather it didn't.

## Supported versions

Fixes go into the latest release only. Upgrade to it before reporting.

## Checking a download

Each release archive on the [releases page](https://github.com/mujudev/workbay/releases) has a signed record of the workflow run that built it. To check that an archive you downloaded was built by this repository's release workflow, use the [GitHub CLI](https://cli.github.com):

```sh
gh attestation verify workbay-aarch64-apple-darwin.tar.xz --repo mujudev/workbay
```

## What counts

workbay runs `git`, `gh`, and shell commands from your own config, and it reads workspaces that other people may have created. We treat these as vulnerabilities:

- A workspace, template, or plan file that makes `wb` run commands, or write or delete files outside the workspace, when you run an ordinary command in it.
- Anything that leaks credentials or tokens.
- Weaknesses in the release pipeline or the published binaries.

The default template's `.claude/settings.json` lets agents run common commands without asking, and its deny rules keep Claude's file tools away from credential files. Those rules are best-effort for shell commands: a script an agent runs can still read the files. The opt-in `claude-sandbox` layer closes that gap with Claude Code's sandbox. A way to read credentials from inside that sandbox without your approval counts as a vulnerability. Wanting a stricter or looser allow list doesn't; change it in your own template.
