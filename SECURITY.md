# Security policy

## Reporting a vulnerability

Please don't report security problems in public issues. Report them privately through GitHub instead: on the repository's **Security** tab, choose **Report a vulnerability**. If that isn't available to you, open an issue that asks a maintainer to contact you, without any details.

Include what you found, how to reproduce it, and the workbay version (`wb --version`). You'll get a reply within a week. Once there's a fix, it goes out in a release, and the advisory credits you unless you'd rather it didn't.

## Supported versions

Fixes go into the latest release only. Upgrade to it before reporting.

## What counts

workbay runs `git`, `gh`, and shell commands from your own config, and it reads workspaces that other people may have created. We treat these as vulnerabilities:

- A workspace, template, or plan file that makes `wb` run commands, or write or delete files outside the workspace, when you run an ordinary command in it.
- Anything that leaks credentials or tokens.
- Weaknesses in the release pipeline or the published binaries.

The default template's `.claude/settings.json` gives agents broad permissions on purpose. Report a problem with it if a rule doesn't do what it says, not because you'd choose stricter rules; you can tighten them in your own template.
