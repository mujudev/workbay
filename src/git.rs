//! The git operations workbay needs. They run the `git` program rather than a library,
//! so your git config, credential helpers, and SSH setup apply as usual.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::process;

/// Whether to count untracked files as changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untracked {
    Include,
    Exclude,
}

/// Whether to override git's safety checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Force {
    Yes,
    No,
}

/// How to populate a new worktree.
#[derive(Clone, Copy, Debug)]
pub enum Checkout<'a> {
    /// A local branch that already exists.
    Existing { branch: &'a str },
    /// A new local branch tracking an existing remote branch.
    Track { branch: &'a str, upstream: &'a str },
    /// A new branch starting at `start`, with no upstream yet.
    NewBranch { branch: &'a str, start: &'a str },
    /// A detached HEAD at `start`.
    Detached { start: &'a str },
}

/// One entry from `git worktree list`.
#[derive(Clone, Debug)]
pub struct Worktree {
    pub path: PathBuf,
    /// The checked-out branch, or `None` when HEAD is detached.
    pub branch: Option<String>,
}

pub fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir);
    cmd
}

/// A `git` command that fails instead of prompting for credentials. For work that runs
/// in parallel or in the background, where a prompt would hang or interleave.
pub fn git_batch(dir: &Path) -> Command {
    let mut cmd = git(dir);
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

/// The installed git version as (major, minor), if git runs.
pub fn version() -> Option<(u32, u32)> {
    let text = process::output(Command::new("git").arg("--version")).ok()?;
    let number = text.split_whitespace().nth(2)?;
    let mut parts = number.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Clones `url` into `dest`. With `quiet`, git prints nothing and never prompts.
pub fn clone(url: &str, dest: &Path, quiet: bool) -> Result<()> {
    let mut cmd = Command::new("git");
    cmd.arg("clone");
    if quiet {
        cmd.arg("--quiet").env("GIT_TERMINAL_PROMPT", "0");
    }
    cmd.arg("--").arg(url).arg(dest);
    if quiet {
        process::output(&mut cmd)?;
    } else {
        process::run_visible(&mut cmd)?;
    }
    Ok(())
}

pub fn fetch(dir: &Path) -> Result<()> {
    process::output(git_batch(dir).args(["fetch", "--quiet", "--prune", "origin"]))?;
    Ok(())
}

/// The default branch of the main clone at `dir`, e.g. "main": the remote's (from
/// origin/HEAD), or for a repo with no remote, or one whose remote is still empty, the
/// branch the main clone is on (main clones stay on their default branch).
pub fn default_branch(dir: &Path) -> Result<String> {
    if let Some(branch) = origin_head(dir) {
        return Ok(branch);
    }
    let unknown = || format!("can't work out the default branch of {}", dir.display());
    if has_remote(dir) {
        // origin/HEAD isn't set in some clones; ask the remote.
        let _ = process::succeeds(git_batch(dir).args(["remote", "set-head", "origin", "--auto"]));
        if let Some(branch) = origin_head(dir) {
            return Ok(branch);
        }
        // A remote with branches, or one we can't reach, has a default we couldn't learn:
        // never guess it from the checked-out branch, which decides what counts as merged.
        if has_remote_branches(dir) || !remote_is_empty(dir) {
            bail!(unknown());
        }
    }
    current_branch(dir)?.with_context(unknown)
}

/// Whether `origin` has any branches here (as of the last fetch).
pub fn has_remote_branches(dir: &Path) -> bool {
    process::output(git(dir).args([
        "for-each-ref",
        "--count=1",
        "--format=x",
        "refs/remotes/origin",
    ]))
    .is_ok_and(|refs| !refs.trim().is_empty())
}

/// Whether `origin` answers and has no branches: connected, not pushed to yet.
fn remote_is_empty(dir: &Path) -> bool {
    process::output(git_batch(dir).args(["ls-remote", "--heads", "origin"]))
        .is_ok_and(|heads| heads.trim().is_empty())
}

pub fn remove_remote(dir: &Path, name: &str) -> Result<()> {
    process::output(git(dir).args(["remote", "remove", "--", name]))?;
    Ok(())
}

/// What branches of a repo are compared against when counting their commits:
/// `origin/<default>`, or the local default branch while the remote doesn't have it (no
/// remote yet, not pushed yet, or renamed: then more commits are counted, never fewer).
pub fn base_ref(dir: &Path, default: &str) -> String {
    let remote = format!("origin/{default}");
    if ref_exists(dir, &format!("refs/remotes/{remote}")) {
        remote
    } else {
        default.to_owned()
    }
}

/// Whether `reference` has commits no local branch has.
pub fn has_commits_beyond_branches(dir: &Path, reference: &str) -> bool {
    count(git(dir).args(["rev-list", "--count", reference, "--not", "--branches"]))
        .is_ok_and(|n| n > 0)
}

/// Remembers `origin/<default>` as the remote's default branch, before the remote has it
/// (a repo just connected): so it isn't guessed later from whatever branch is pushed.
pub fn set_origin_head(dir: &Path, default: &str) -> Result<()> {
    process::output(git(dir).args([
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        &format!("refs/remotes/origin/{default}"),
    ]))?;
    Ok(())
}

/// The remote branches of `origin` here (as of the last fetch), as full refs.
pub fn remote_branches(dir: &Path) -> Vec<String> {
    process::output(git(dir).args(["for-each-ref", "--format=%(refname)", "refs/remotes/origin"]))
        .map(|refs| refs.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Whether some local branch has HEAD's commit (a detached HEAD may have commits no
/// branch has).
pub fn head_on_a_branch(dir: &Path) -> bool {
    // Not `git branch --contains`, which lists the detached HEAD itself.
    process::output(git(dir).args([
        "for-each-ref",
        "--count=1",
        "--format=x",
        "--contains",
        "HEAD",
        "refs/heads",
    ]))
    .is_ok_and(|branches| !branches.trim().is_empty())
}

pub fn add_remote(dir: &Path, name: &str, url: &str) -> Result<()> {
    process::output(git(dir).args(["remote", "add", "--", name, url]))?;
    Ok(())
}

/// Whether `rev` names a commit in the repo at `dir`. A `rev` starting with `-` would be
/// read as an option, so it never does (`--end-of-options` needs git 2.30).
pub fn resolves(dir: &Path, rev: &str) -> bool {
    !rev.starts_with('-')
        && process::succeeds(git(dir).args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ]))
        .unwrap_or(false)
}

/// Whether the repo at `dir` has an `origin`, the remote wb fetches, pushes, and compares
/// against. A remote by another name leaves it local only, as far as wb is concerned.
pub fn has_remote(dir: &Path) -> bool {
    remote_url(dir, "origin").is_some()
}

fn origin_head(dir: &Path) -> Option<String> {
    let head = process::output(git(dir).args([
        "symbolic-ref",
        "--quiet",
        "--short",
        "refs/remotes/origin/HEAD",
    ]))
    .ok()?;
    let branch = head.strip_prefix("origin/").unwrap_or(&head);
    (!branch.is_empty()).then(|| branch.to_owned())
}

/// The checked-out branch, or `None` when HEAD is detached.
pub fn current_branch(dir: &Path) -> Result<Option<String>> {
    let branch = process::output(git(dir).args(["branch", "--show-current"]))?;
    Ok((!branch.is_empty()).then_some(branch))
}

pub fn change_count(dir: &Path, untracked: Untracked) -> Result<usize> {
    let mut cmd = git(dir);
    cmd.args(["status", "--porcelain"]);
    if untracked == Untracked::Exclude {
        cmd.arg("--untracked-files=no");
    }
    Ok(process::output(&mut cmd)?.lines().count())
}

/// Uncommitted changes and upstream distance, from one `git status`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Changed files, untracked ones included.
    pub changes: usize,
    /// Commits behind and ahead of the upstream, or `None` without one.
    pub behind_ahead: Option<(u32, u32)>,
    /// Whether the branch has an upstream configured, even one that's gone (deleted
    /// after a merge) or was never fetched.
    pub has_upstream: bool,
}

pub fn summary(dir: &Path) -> Result<Summary> {
    let text = process::output(git(dir).args(["status", "--porcelain=v2", "--branch"]))?;
    Ok(parse_summary(&text))
}

fn parse_summary(text: &str) -> Summary {
    let mut summary = Summary::default();
    for line in text.lines() {
        if line.starts_with("# branch.upstream ") {
            summary.has_upstream = true;
        } else if let Some(counts) = line.strip_prefix("# branch.ab ") {
            let mut parts = counts.split_whitespace();
            let ahead = parts.next().and_then(|n| n.strip_prefix('+')?.parse().ok());
            let behind = parts.next().and_then(|n| n.strip_prefix('-')?.parse().ok());
            summary.behind_ahead = behind.zip(ahead);
        } else if !line.starts_with('#') {
            summary.changes += 1;
        }
    }
    summary
}

/// Commits reachable from HEAD that aren't on any remote branch.
pub fn unpushed_commits(dir: &Path) -> Result<usize> {
    count(git(dir).args(["rev-list", "--count", "HEAD", "--not", "--remotes"]))
}

/// How many commits are in `range`, like `abc123..HEAD`.
pub fn count_commits(dir: &Path, range: &str) -> Result<usize> {
    count(git(dir).args(["rev-list", "--count", range, "--"]))
}

/// Commits on any local branch that aren't on any remote branch.
pub fn unpushed_branch_commits(dir: &Path) -> Result<usize> {
    count(git(dir).args(["rev-list", "--count", "--branches", "--not", "--remotes"]))
}

fn count(cmd: &mut Command) -> Result<usize> {
    let text = process::output(cmd)?;
    text.trim().parse().with_context(|| {
        format!(
            "unexpected output from `{}`: {text}",
            process::describe(cmd)
        )
    })
}

/// The commit HEAD points at.
pub fn head(dir: &Path) -> Result<String> {
    process::output(git(dir).args(["rev-parse", "HEAD"]))
}

/// Whether `branch` has an upstream configured (it was pushed with `-u`, or tracks a
/// remote branch), even if the remote branch has since been deleted and pruned.
pub fn has_push_target(dir: &Path, branch: &str) -> bool {
    let key = format!("branch.{branch}.merge");
    process::succeeds(git(dir).args(["config", "--get", &key])).unwrap_or(false)
}

/// Whether `commit` is an ancestor of (or the same as) `of`. Both are revisions workbay
/// builds itself, like `HEAD` and `origin/main`, or full commit IDs it has checked.
pub fn is_ancestor(dir: &Path, commit: &str, of: &str) -> bool {
    process::succeeds(git(dir).args(["merge-base", "--is-ancestor", commit, of])).unwrap_or(false)
}

/// The author dates (YYYY-MM-DD) of the commits in `range`, like `origin/main..HEAD`,
/// newest first.
pub fn commit_dates(dir: &Path, range: &str) -> Result<Vec<String>> {
    let text =
        process::output(git(dir).args(["log", "--format=%ad", "--date=short", range, "--"]))?;
    Ok(text.lines().map(str::to_owned).collect())
}

/// The commit `branch` pointed at when it was created, from its reflog (the oldest
/// entry). `None` if the reflog is gone or empty.
pub fn branch_start(dir: &Path, branch: &str) -> Option<String> {
    let full = format!("refs/heads/{branch}");
    let text =
        process::output(git(dir).args(["reflog", "show", "--format=%H", &full, "--"])).ok()?;
    text.lines().last().map(str::to_owned)
}

/// git's `user.name` as seen from `dir`, if it's set.
pub fn user_name(dir: &Path) -> Option<String> {
    process::output(git(dir).args(["config", "user.name"]))
        .ok()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// Whether git tracks `path` (relative to `dir`, the top of a checkout).
/// Paths under `pathspec` with uncommitted changes (untracked ones included), relative to
/// the repo root. Empty when `dir` isn't a git repo.
pub fn changed_paths(dir: &Path, pathspec: &str) -> Vec<String> {
    process::output(git(dir).args([
        "status",
        "--porcelain",
        "--no-renames",
        "--untracked-files=all",
        "--",
        pathspec,
    ]))
    .map(|text| {
        text.lines()
            .filter_map(|line| line.get(3..))
            .map(|path| path.trim_matches('"').to_owned())
            .collect()
    })
    .unwrap_or_default()
}

/// The value of the git attribute `name` for `path` (like `lfs` for `filter`), or `None`
/// when it's unset or git fails.
pub fn attribute(dir: &Path, path: &str, name: &str) -> Option<String> {
    let text = process::output(git(dir).args(["check-attr", name, "--", path])).ok()?;
    let value = text.trim().rsplit(": ").next()?;
    (!matches!(value, "unspecified" | "unset" | "")).then(|| value.to_owned())
}

/// The files git can see in the repo at `dir`: tracked, or untracked and not ignored.
pub fn visible_files(dir: &Path) -> Result<Vec<String>> {
    let text = process::output(git(dir).args([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ]))?;
    let mut files: Vec<String> = text
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

/// Whether `pathspec` has changes git doesn't have, untracked files included. Fails when
/// git does, so a caller can refuse instead of guessing.
pub fn has_changes(dir: &Path, pathspec: &str) -> Result<bool> {
    let text = process::output(git(dir).args([
        "status",
        "--porcelain",
        "--untracked-files=all",
        "--",
        pathspec,
    ]))?;
    Ok(!text.trim().is_empty())
}

pub fn is_tracked(dir: &Path, path: &str) -> bool {
    process::output(git(dir).args(["ls-files", "--", path])).is_ok_and(|out| !out.is_empty())
}

/// Whether a full ref name (like `refs/heads/main`) exists.
pub fn ref_exists(dir: &Path, full_ref: &str) -> bool {
    process::succeeds(git(dir).args(["show-ref", "--verify", "--quiet", full_ref])).unwrap_or(false)
}

/// Every worktree of the repo at `main`, the main clone first.
pub fn worktrees(main: &Path) -> Result<Vec<Worktree>> {
    let text = process::output(git(main).args(["worktree", "list", "--porcelain"]))?;
    Ok(parse_worktrees(&text))
}

fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut list = Vec::new();
    let mut current: Option<Worktree> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            list.extend(current.take());
            current = Some(Worktree {
                path: PathBuf::from(path),
                branch: None,
            });
        } else if let Some(branch) = line.strip_prefix("branch ")
            && let Some(worktree) = current.as_mut()
        {
            let short = branch.strip_prefix("refs/heads/").unwrap_or(branch);
            worktree.branch = Some(short.to_owned());
        }
    }
    list.extend(current);
    list
}

pub fn add_worktree(main: &Path, path: &Path, checkout: Checkout<'_>) -> Result<()> {
    let mut cmd = git(main);
    cmd.args(["worktree", "add", "--quiet"]);
    match checkout {
        Checkout::Existing { branch } => {
            cmd.arg("--").arg(path).arg(branch);
        }
        Checkout::Track { branch, upstream } => {
            cmd.args(["--track", "-b", branch, "--"])
                .arg(path)
                .arg(upstream);
        }
        Checkout::NewBranch { branch, start } => {
            cmd.args(["--no-track", "-b", branch, "--"])
                .arg(path)
                .arg(start);
        }
        Checkout::Detached { start } => {
            cmd.args(["--detach", "--"]).arg(path).arg(start);
        }
    }
    process::output(&mut cmd)?;
    Ok(())
}

pub fn remove_worktree(main: &Path, path: &Path, force: Force) -> Result<()> {
    let mut cmd = git(main);
    cmd.args(["worktree", "remove"]);
    if force == Force::Yes {
        cmd.arg("--force");
    }
    cmd.arg(path);
    process::output(&mut cmd)?;
    Ok(())
}

/// Whether a worktree's branch is merged into `origin/<default>`: pushed (its upstream
/// setting, which outlives the remote branch: GitHub deletes merged branches, and
/// fetches prune them), moved since it was created (a branch nobody committed to is
/// also "in" the default branch, but nothing about it was merged), and every commit in
/// the default branch. As of the last fetch.
pub fn merged_into(path: &Path, branch: &str, default: &str) -> bool {
    if !has_push_target(path, branch) {
        return false;
    }
    let (Some(start), Ok(head)) = (branch_start(path, branch), head(path)) else {
        return false;
    };
    start != head && is_ancestor(path, "HEAD", &format!("origin/{default}"))
}

/// Forgets worktrees whose directories are gone. Best effort.
pub fn prune_worktrees(main: &Path) {
    let _ = process::output(git(main).args(["worktree", "prune"]));
}

/// The upstream of a local branch, like `origin/fix`, if it has one.
pub fn upstream(dir: &Path, branch: &str) -> Option<String> {
    let spec = format!("{branch}@{{upstream}}");
    process::output(git(dir).args(["rev-parse", "--abbrev-ref", "--symbolic-full-name", &spec]))
        .ok()
        .map(|out| out.trim().to_owned())
        .filter(|upstream| !upstream.is_empty())
}

/// Deletes the branch whatever git thinks of it. Only for a branch whose commits are all
/// in another branch.
pub fn delete_branch(main: &Path, branch: &str) -> bool {
    process::succeeds(git(main).args(["branch", "-D", "--", branch])).unwrap_or(false)
}

/// Deletes the branch if git considers it merged: into HEAD, or into its upstream (so a
/// pushed branch counts, merged into the default branch or not).
pub fn delete_branch_if_merged(main: &Path, branch: &str) -> bool {
    process::succeeds(git(main).args(["branch", "-d", branch])).unwrap_or(false)
}

/// Fast-forwards the current branch to `upstream`. Returns false if that isn't possible.
pub fn fast_forward(dir: &Path, upstream: &str) -> Result<bool> {
    process::succeeds(git(dir).args(["merge", "--quiet", "--ff-only", upstream]))
}

/// The subset of `paths` (relative to `dir`) that git ignores.
pub fn ignored(dir: &Path, paths: &[String]) -> Result<Vec<String>> {
    use std::io::Write as _;

    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut child = git(dir)
        .args(["check-ignore", "--stdin", "-z"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("couldn't run `git check-ignore`")?;
    {
        let mut stdin = child
            .stdin
            .take()
            .context("git check-ignore has no stdin")?;
        for path in paths {
            stdin.write_all(path.as_bytes())?;
            stdin.write_all(b"\0")?;
        }
    }
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .context("git check-ignore has no stdout")?
        .read_to_string(&mut stdout)?;
    let status = child.wait()?;
    // Exit code 1 means "nothing is ignored"; anything above that is an error.
    if status.code().is_some_and(|code| code > 1) {
        bail!("`git check-ignore` failed in {}", dir.display());
    }
    Ok(stdout
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

pub fn init(dir: &Path) -> Result<()> {
    process::output(git(dir).args(["init", "--quiet"]))?;
    Ok(())
}

pub fn add(dir: &Path, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    process::output(git(dir).args(["add", "--"]).args(paths))?;
    Ok(())
}

/// Commits exactly these paths (which must be staged or tracked), leaving anything
/// else that's staged alone.
pub fn commit(dir: &Path, message: &str, paths: &[String]) -> Result<()> {
    process::output(
        git(dir)
            .args(["commit", "--quiet", "-m", message, "--"])
            .args(paths),
    )?;
    Ok(())
}

/// A new, empty repo at `dir` on `branch`.
pub fn init_on(dir: &Path, branch: &str) -> Result<()> {
    process::output(Command::new("git").args(["init", "--quiet", "--"]).arg(dir))?;
    // Not `git init -b`, which needs git 2.28.
    process::output(git(dir).args(["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")]))?;
    Ok(())
}

/// The first commit of a new repo: everything in it (a scaffold, say), or nothing, so
/// branches and worktrees have something to start from.
pub fn first_commit(dir: &Path) -> Result<()> {
    process::output(git(dir).args(["add", "--all"]))?;
    process::output(git(dir).args(["commit", "--quiet", "--allow-empty", "-m", "Initial commit"]))
        .context(
            "git couldn't make the first commit; set your name and email with \
             `git config --global user.name ...` and `user.email`",
        )?;
    Ok(())
}

/// The branch `git init` starts on: `init.defaultBranch`, or `main`.
pub fn init_default_branch() -> String {
    process::output(Command::new("git").args(["config", "--get", "init.defaultBranch"]))
        .ok()
        .filter(|branch| !branch.is_empty())
        .unwrap_or_else(|| "main".to_owned())
}

pub fn has_commits(dir: &Path) -> bool {
    process::succeeds(git(dir).args(["rev-parse", "--verify", "--quiet", "HEAD"])).unwrap_or(false)
}

pub fn remote_url(dir: &Path, remote: &str) -> Option<String> {
    process::output(git(dir).args(["remote", "get-url", remote])).ok()
}

/// A remote URL fit to print: without a login or token (`https://user:token@host/...`),
/// and a local path without `.` and `..` components (`git clone ../remotes/x` records
/// `/work/../remotes/x`).
pub fn display_url(url: &str) -> String {
    if let Some((scheme, rest)) = url.split_once("://") {
        let end = rest.find('/').unwrap_or(rest.len());
        return match rest[..end].rfind('@') {
            Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
            None => url.to_owned(),
        };
    }
    let path = Path::new(url);
    if !path.is_absolute() {
        return url.to_owned();
    }
    let mut tidy = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                tidy.pop();
            }
            std::path::Component::CurDir => {}
            other => tidy.push(other),
        }
    }
    tidy.display().to_string()
}

/// Pushes the current branch, setting its upstream to origin if it has none.
pub fn push(dir: &Path) -> Result<()> {
    let has_upstream =
        process::succeeds(git(dir).args(["rev-parse", "--abbrev-ref", "@{upstream}"]))?;
    let mut cmd = git(dir);
    if has_upstream {
        cmd.arg("push");
    } else {
        cmd.args(["push", "--set-upstream", "origin", "HEAD"]);
    }
    process::run_visible(&mut cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_urls_hide_tokens_and_dot_dots() {
        assert_eq!(
            display_url("https://x-access-token:secret@github.com/org/ws.git"),
            "https://github.com/org/ws.git"
        );
        assert_eq!(
            display_url("https://github.com/org/a@b.git"),
            "https://github.com/org/a@b.git"
        );
        assert_eq!(
            display_url("git@github.com:org/ws.git"),
            "git@github.com:org/ws.git"
        );
        assert_eq!(display_url("/work/../remotes/ws.git"), "/remotes/ws.git");
    }

    #[test]
    fn parses_status_summaries() {
        let text = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n\
                    # branch.ab +2 -3\n1 .M N... 100644 100644 100644 a b src/x.rs\n\
                    ? new.txt\n";
        assert_eq!(
            parse_summary(text),
            Summary {
                changes: 2,
                behind_ahead: Some((3, 2)),
                has_upstream: true,
            }
        );
        // An upstream that's gone: configured, but nothing to compare against.
        assert_eq!(
            parse_summary("# branch.head topic\n# branch.upstream origin/topic\n"),
            Summary {
                changes: 0,
                behind_ahead: None,
                has_upstream: true,
            }
        );
        assert_eq!(
            parse_summary("# branch.oid abc\n# branch.head topic\n"),
            Summary::default()
        );
    }

    #[test]
    fn parses_worktree_list() {
        let text = "worktree /ws/repos/app\nHEAD 1111\nbranch refs/heads/main\n\n\
                    worktree /ws/worktrees/app/fix\nHEAD 2222\nbranch refs/heads/me/fix\n\n\
                    worktree /ws/worktrees/app/pr-7\nHEAD 3333\ndetached\n";
        let list = parse_worktrees(text);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].path, PathBuf::from("/ws/repos/app"));
        assert_eq!(list[0].branch.as_deref(), Some("main"));
        assert_eq!(list[1].branch.as_deref(), Some("me/fix"));
        assert_eq!(list[2].branch, None);
    }
}
