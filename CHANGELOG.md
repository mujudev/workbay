# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.3](https://github.com/mujudev/workbay/compare/v0.3.2...v0.3.3)

Released on 2026-12-29.

### Added

- one task across repos: the same branch in each, from one command
- repos with no remote are shown as local only, and kept safe
- wb repo new, for a repo that doesn't exist yet
- the first sync of a cloned workspace says what it has agents do
- re-trial fixes: clearer brief, doctor and template output
- agent guidance for worktree sessions, inferred reasons, one argument name

### Fixed

- cross-repo polish from the trial: labelled output, the rest of the task in view
- new-repo polish from the trial: fitting push hints, publishing all branches
- re-trial polish: did-you-mean for wb cd, clearer messages, safer trust note
- re-trial polish: agent guidance, shorter hints, fuller trust note
- no borrowed branch prefixes, and the first push is spelled out

## [0.3.2](https://github.com/mujudev/workbay/compare/v0.3.1...v0.3.2)

Released on 2026-12-29.

### Added

- re-trial polish: merged plans flagged offline, friendlier names, more checks
- clearer CLI messages: did-you-mean, PR column notes, next steps, plurals
- smarter upgrades: unedited files update, upgrade.diff takes git apply
- agent guidance: commit hints, the main session, and a lighter AGENTS.md
- join a teammate's workspace: recreate plan worktrees, sync the workspace
- drift covers main clone edits, and status shows unpushed commits
- wb plan set and wb plan step, so plans don't need hand edits
- plan commands know the worktree's plan, and starting a task is guided

### Fixed

- re-trial polish: borrowed prefixes warn, wb config set, clearer guidance
- the branch prefix is personal, not the workspace creator's
- destructive wb commands always ask, and wb cd stays in the workspace

## [0.3.1](https://github.com/mujudev/workbay/compare/v0.3.0...v0.3.1)

Released on 2026-12-23.

### Added

- wb doctor checks documents, links, and files; --strict for CI
- wb upgrade --split-decisions moves notes/decisions.md into decision files
- the default document set: decisions, research, runbooks, postmortems, specs
- document types, defined by templates, and wb new

### Fixed

- worktree sessions get the workspace's permissions, and same-day commits count as unlogged

## [0.3.0](https://github.com/mujudev/workbay/compare/v0.2.2...v0.3.0)

Released on 2026-12-22.

### Added

- agent reminders to log commits, through wb plan check --hook
- drift detection, wb plan check, and doctor checks for logs and worktree files
- [**breaking**] plan states, wb status --by-plan, and a schema version in all JSON output

### Fixed

- count same-day commits as unlogged, remember every reminder, and no false missing worktrees

## [0.2.2](https://github.com/mujudev/workbay/compare/v0.2.1...v0.2.2)

Released on 2026-12-22.

### Added

- session procedures in AGENTS.md, and a wb brief for the worktree's plan
- steer agents to wb for clones and worktrees, and suggest the skill and doctor
- write template worktree files into each new worktree

### Fixed

- one ownership rule for every command, safe brief commands, and /wrap without the procedure

## [0.2.1](https://github.com/mujudev/workbay/compare/v0.2.0...v0.2.1)

Released on 2026-12-22.

### Added

- plan progress log, plans that claim worktrees, plan done, and wb clean

### Fixed

- make wb clean and plan edits safe for reused names and concurrent agents

## [0.2.0](https://github.com/mujudev/workbay/compare/v0.1.1...v0.2.0)

Released on 2026-12-17.

### Added

- add an Agent Skill that teaches coding agents to use wb
- *(cli)* [**breaking**] print every command's help at once with `wb help --all`

### Other

- allow untracked files like .env in main clones

## [0.1.1](https://github.com/mujudev/workbay/compare/v0.1.0...v0.1.1)

Released on 2026-12-16.

### Other

- *(deps)* bump jiff from 1.1.0 to 1.1.1 in the dependencies group

## [0.1.0](https://github.com/mujudev/workbay/releases/tag/v0.1.0)

Released on 2026-12-16.

### Added

- add --json to `wb worktree ls` and `wb plan ls`
- *(cli)* name the worktree command `worktree`, with `wt` as its alias
- *(template)* deny more credential files and add an opt-in sandbox layer
- *(wt)* start from the last fetch when fetching fails
- *(cli)* show examples and fuller descriptions in --help
- port workspace scaffolding and management to the wb CLI

### Fixed

- keep workspace contents from reaching outside the workspace

### Other

- say workbay is in beta until 1.0, and fix the version bump rules
- *(deps)* update serde to 1.0.230, since 1.0.229 was yanked
- *(status)* one gh call per repo and one git call per worktree
- add user guides and a security policy
- drop doc comments that restate the code
- add AGENTS.md tool examples and an example wb-open plugin
- add README, contributing guide, template guide, and agent instructions
- cover optional template variables in strict mode
- automate releases with release-plz and dist
- set up Rust project with lint, CI, and license files
