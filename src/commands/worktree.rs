//! `wb worktree`: worktrees, one per task, under `worktrees/<repo>/<slug>/`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use anyhow::{Context, Result, bail};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::Serialize;

use crate::cli::{WorktreeCommand, WorktreeNewArgs};
use crate::commands::plan;
use crate::config::{Config, InstallMode, PrefixSource};
use crate::git::Checkout;
use crate::workspace::Workspace;
use crate::{
    config, git, github, hooks, json, plan_state, plans, process, records, shell, ui, workspace,
    worktree_files,
};

pub fn run(command: &WorktreeCommand) -> Result<()> {
    let workspace = Workspace::discover()?;
    match command {
        WorktreeCommand::New(args) => match args.repo.as_deref() {
            Some(repos) => new_in(&workspace, args, repos),
            None => recreate(&workspace, args),
        },
        WorktreeCommand::Remove {
            repo,
            worktree,
            force,
        } => remove_in(&workspace, repo, worktree, *force),
        WorktreeCommand::List { repo, json } => list(&workspace, repo.as_deref(), *json),
    }
}

/// `api,web`: the repos a command names, in order, each once.
fn repo_list(repos: &str) -> Result<Vec<String>> {
    let mut names: Vec<String> = Vec::new();
    for name in repos.split(',').map(str::trim) {
        if name.is_empty() {
            bail!("'{repos}' has an empty repo name; separate repos with commas: api,web");
        }
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

/// `wb worktree new <repos> <topic>`: one worktree, or the same branch in several repos
/// for a task that spans them. Everything that can be checked is, before anything is
/// made; the first repo's path is printed, so `cd "$(wb worktree new ...)"` still works.
fn new_in(workspace: &Workspace, args: &WorktreeNewArgs, repos: &str) -> Result<()> {
    let names = repo_list(repos)?;
    let expected = if names.len() > 1 {
        check_all(workspace, args, &names)?
    } else {
        Vec::new()
    };
    // Each repo was fetched by the check above, when there was one.
    let fetch = expected.is_empty();
    let mut made: Vec<PathBuf> = Vec::new();
    for repo in &names {
        // Several repos: each one's lines say which it is.
        let _scope = (names.len() > 1).then(|| ui::Scope::new(repo));
        match new(workspace, args, repo, fetch) {
            Ok(path) => made.push(path),
            Err(err) if made.is_empty() && !expected.iter().any(|path| path.exists()) => {
                return Err(err);
            }
            Err(err) => {
                // Every worktree that exists now, the failed repo's own included.
                let list: Vec<String> = expected
                    .iter()
                    .filter(|path| path.exists())
                    .map(|path| workspace.relative(path))
                    .collect();
                return Err(err.context(format!(
                    "made {} before {repo} failed; `wb worktree rm` removes them",
                    list.join(", ")
                )));
            }
        }
    }
    let first = made.first().context("no repo named")?;
    if made.len() > 1 {
        let rest: Vec<String> = made[1..]
            .iter()
            .map(|path| workspace.relative(path))
            .collect();
        ui::note(format_args!(
            "also made {} (the path printed is {}'s)",
            rest.join(", "),
            names[0]
        ));
    }
    println!("{}", first.display());
    shell::request_cd(first)?;
    Ok(())
}

/// Before a worktree in several repos is made, everything that can fail without making
/// one: each repo cloned and fetched, one branch for all of them (it exists in every repo,
/// or in none, so none checks it out while another makes a new one), a start point (or
/// `--base`) in each, and free paths. Returns the paths the worktrees will have.
fn check_all(
    workspace: &Workspace,
    args: &WorktreeNewArgs,
    names: &[String],
) -> Result<Vec<PathBuf>> {
    if args.pr.is_some() {
        bail!("--pr checks out a pull request in one repo; name one repo");
    }
    let requested = args
        .branch
        .as_deref()
        .context("give a branch name for the worktrees")?;
    if args
        .base
        .as_deref()
        .is_some_and(|base| base.starts_with('-'))
    {
        bail!("--base can't start with '-'");
    }
    let config = Config::load()?;
    // The branch each repo would get (the topic, or <prefix>/<topic> when it's new there),
    // and whether it exists there already.
    let mut planned = Vec::new();
    for repo in names {
        let main = workspace.require_clone(repo)?;
        fetch_repo(&main, repo);
        let (branch, slug) = branch_and_slug(workspace, &config, &main, requested)?;
        let exists = git::ref_exists(&main, &format!("refs/heads/{branch}"))
            || git::ref_exists(&main, &format!("refs/remotes/origin/{branch}"));
        planned.push((repo.as_str(), main, branch, slug, exists));
    }
    let list = |exists: bool| {
        planned
            .iter()
            .filter(|(.., e)| *e == exists)
            .map(|(repo, ..)| *repo)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let first = &planned[0].2;
    if planned.iter().any(|(.., branch, _, _)| branch != first) {
        bail!(
            "{requested} names an existing branch in {} but a new one in {}; one task gets one \
             branch, so name a new topic, or create it in each first",
            list(true),
            list(false)
        );
    }
    if planned.iter().any(|(.., e)| *e) && planned.iter().any(|(.., e)| !*e) {
        bail!(
            "{first} exists in {} but not in {}; one task gets one branch, so name a new topic, \
             or create {first} in each first",
            list(true),
            list(false)
        );
    }
    let mut paths = Vec::new();
    for (repo, main, _, slug, exists) in &planned {
        let path = workspace.worktrees_dir().join(repo).join(slug);
        ensure_free(workspace, &path)?;
        // A new branch needs somewhere to start; an existing one doesn't.
        if !exists {
            match args.base.as_deref() {
                Some(base) if !git::resolves(main, base) => {
                    bail!("--base {base} isn't a commit in {repo}")
                }
                Some(_) => {}
                None => {
                    start_point(workspace, main, repo)?;
                }
            }
        }
        paths.push(path);
    }
    Ok(paths)
}

/// `wb worktree rm <repos> <worktree>`: each in turn, with the usual refusals; one that
/// refuses stops the rest, and says which were removed.
fn remove_in(workspace: &Workspace, repos: &str, target: &str, force: bool) -> Result<()> {
    let names = repo_list(repos)?;
    let mut removed: Vec<&str> = Vec::new();
    for repo in &names {
        if let Err(err) = remove(workspace, repo, target, force) {
            if names.len() == 1 {
                return Err(err);
            }
            let done = if removed.is_empty() {
                "nothing removed".to_owned()
            } else {
                format!("removed {target} from {} first", removed.join(", "))
            };
            return Err(err.context(format!("{repo}: refused ({done})")));
        }
        removed.push(repo);
    }
    Ok(())
}

fn new(workspace: &Workspace, args: &WorktreeNewArgs, repo: &str, fetch: bool) -> Result<PathBuf> {
    let config = Config::load()?;
    let main = workspace.require_clone(repo)?;
    // Find the plan before creating anything, so a typo fails early.
    let owning_plan = args
        .plan
        .as_deref()
        .map(|query| find_plan(workspace, query))
        .transpose()?;
    if fetch {
        fetch_repo(&main, repo);
    }
    let repo_worktrees = workspace.worktrees_dir().join(repo);

    let (path, branch) = if let Some(number) = args.pr {
        if !github::is_available() {
            bail!("--pr needs the GitHub CLI, gh (https://cli.github.com)");
        }
        let path = repo_worktrees.join(format!("pr-{number}"));
        ensure_free(workspace, &path)?;
        let start = start_point(workspace, &main, repo)?;
        fs::create_dir_all(&repo_worktrees)?;
        git::add_worktree(&main, &path, Checkout::Detached { start: &start })?;
        if let Err(err) = github::checkout_pull_request(&path, number) {
            let _ = git::remove_worktree(&main, &path, git::Force::Yes);
            return Err(err.context(format!("couldn't check out PR #{number}")));
        }
        let branch = git::current_branch(&path)?.unwrap_or_else(|| format!("pr-{number}"));
        ui::note(format_args!(
            "created worktree for PR #{number} (branch {branch})"
        ));
        (path, branch)
    } else {
        let requested = args
            .branch
            .as_deref()
            .context("give a branch name or --pr <number>")?;
        check_out_branch(workspace, &config, &main, args, repo, requested)?
    };

    copy_ignored_files(&main, &path, &config)?;
    write_worktree_files(workspace, &config, repo, &branch, &path);
    install_dependencies(&path, &config, args)?;
    let relative = workspace.relative(&path);
    run_worktree_hook(workspace, &config, repo, &branch, &path);
    if let Some(found) = &owning_plan {
        record_in_plan(workspace, found, repo, &branch, &relative);
    } else {
        // A plan that already lists the worktree (a teammate's, say) needs nothing.
        let all = plans::load_all(&workspace.root).unwrap_or_default();
        match plans::claiming_plan(&all, repo, &relative, Some(&branch)) {
            // Only an open plan: a done one on a reused path or branch isn't this work's.
            Some(plan) if plan.is_open() => ui::note(format_args!(
                "notes/plans/{} already records it",
                plan.file_name
            )),
            claimant => {
                if let Some(plan) = claimant {
                    ui::warn(format_args!(
                        "notes/plans/{} ({}) also names this worktree or branch; record the new \
                         work in a plan of its own",
                        plan.file_name,
                        plan.status()
                    ));
                }
                ui::note(format_args!(
                    "record this in your plan: repo={repo} branch={branch} worktree={relative} \
                     (or pass --plan <plan> next time)"
                ));
            }
        }
    }
    Ok(path)
}

/// `wb worktree new --plan <plan>` with no repo: creates the worktrees the plan records
/// that aren't here, at their recorded paths, on their recorded branches (see
/// `plan_state::recreatable`). Each entry is on its own: one that fails is reported and
/// the rest still get made.
fn recreate(workspace: &Workspace, args: &WorktreeNewArgs) -> Result<()> {
    if args.pr.is_some() || args.base.is_some() || args.branch.is_some() {
        bail!(
            "to recreate a plan's worktrees, pass only --plan; to make one worktree, name its repo"
        );
    }
    let query = args
        .plan
        .as_deref()
        .context("name a repo, or a plan with --plan")?;
    let config = Config::load()?;
    let plan = find_plan(workspace, query)?;
    let mut created = Vec::new();
    for entry in plan.meta.repos.iter().flatten() {
        let shown = entry.worktree.clone().unwrap_or_default();
        let target = match plan_state::recreatable(workspace, entry) {
            Ok(target) => target,
            Err(None) => continue,
            Err(Some(reason)) if reason == "it's already here" => {
                ui::note(format_args!("{shown} is already here"));
                continue;
            }
            Err(Some(reason)) => {
                ui::warn(format_args!("skipped {shown}: {reason}"));
                continue;
            }
        };
        match recreate_one(workspace, &config, args, &target) {
            Ok(path) => {
                ui::note(format_args!(
                    "recreated {} on {}",
                    target.worktree, target.branch
                ));
                println!("{}", path.display());
                created.push(path);
            }
            Err(err) => ui::warn(format_args!("skipped {}: {err:#}", target.worktree)),
        }
    }
    match created.as_slice() {
        [] => ui::note(format_args!(
            "nothing recreated from notes/plans/{}",
            plan.file_name
        )),
        [only] => {
            shell::request_cd(only)?;
        }
        _ => {}
    }
    Ok(())
}

/// Recreates one recorded worktree, set up like `wb worktree new` sets one up.
fn recreate_one(
    workspace: &Workspace,
    config: &Config,
    args: &WorktreeNewArgs,
    target: &plan_state::Recreatable,
) -> Result<PathBuf> {
    let main = workspace.require_clone(&target.repo)?;
    if let Err(err) = git::fetch(&main) {
        ui::warn(format_args!("couldn't fetch {}: {err:#}", target.repo));
    }
    // A worktree whose directory was deleted is still registered until pruned.
    git::prune_worktrees(&main);
    let path = workspace.root.join(&target.worktree);
    let upstream = format!("origin/{}", target.branch);
    let checkout = if git::ref_exists(&main, &format!("refs/heads/{}", target.branch)) {
        Checkout::Existing {
            branch: &target.branch,
        }
    } else {
        Checkout::Track {
            branch: &target.branch,
            upstream: &upstream,
        }
    };
    fs::create_dir_all(path.parent().context("a worktree path has a parent")?)?;
    git::add_worktree(&main, &path, checkout)?;
    // Not created by wb here: no record that would pre-approve pushing it. From here the
    // worktree exists, so setup problems are warnings, and the hook still runs.
    let _ = records::set(workspace, &target.repo, records::CREATED, &path, "");
    if let Err(err) = copy_ignored_files(&main, &path, config) {
        ui::warn(format_args!(
            "{}: couldn't copy files from the main clone: {err:#}",
            target.worktree
        ));
    }
    write_worktree_files(workspace, config, &target.repo, &target.branch, &path);
    if let Err(err) = install_dependencies(&path, config, args) {
        ui::warn(format_args!("{}: {err:#}", target.worktree));
    }
    run_worktree_hook(workspace, config, &target.repo, &target.branch, &path);
    Ok(path)
}

/// Brings the main clone's view of its remote up to date. Offline, or in an agent
/// sandbox without SSH keys, a worktree from the last fetch beats no worktree, so a failed
/// fetch is a warning. A repo with no remote (`wb repo new`) has nothing to fetch.
fn fetch_repo(main: &Path, repo: &str) {
    if git::remote_url(main, "origin").is_none() {
        return;
    }
    if let Err(err) = git::fetch(main) {
        ui::warn(format_args!("couldn't fetch {repo}: {err:#}"));
        let from = git::default_branch(main).map_or_else(
            |_| "the remote".to_owned(),
            |default| format!("origin/{default}"),
        );
        ui::note(format_args!(
            "using {from} as of the last fetch; run `wb sync` once the remote is reachable"
        ));
    }
}

/// Where a new branch starts: the remote's default branch, as of the last fetch. A repo
/// with no remote yet (`wb repo new`), or whose remote is still empty, starts from its
/// own default branch; one whose remote has branches but not the default (a task branch
/// pushed first, or a rename) can't start a branch.
fn start_point(workspace: &Workspace, main: &Path, repo: &str) -> Result<String> {
    if git::remote_url(main, "origin").is_none() {
        let recorded = workspace
            .manifest
            .repo(repo)
            .map(|recorded| recorded.default_branch.clone())
            .filter(|branch| !branch.is_empty());
        return match recorded {
            Some(branch) => Ok(branch),
            None => git::current_branch(main)?
                .with_context(|| format!("repos/{repo} has no remote and no branch checked out")),
        };
    }
    let default = git::default_branch(main)?;
    if !git::has_remote_branches(main) {
        return Ok(default);
    }
    let start = format!("origin/{default}");
    if !git::ref_exists(main, &format!("refs/remotes/{start}")) {
        bail!(
            "origin has no {default} branch; if repos/{repo} was just connected, push its \
             default branch first: `git -C repos/{repo} push -u origin {}`",
            shell::word(&default)
        );
    }
    Ok(start)
}

/// Runs your `post_worktree` hooks in a new worktree.
fn run_worktree_hook(
    workspace: &Workspace,
    config: &Config,
    repo: &str,
    branch: &str,
    path: &Path,
) {
    hooks::run(
        "post_worktree",
        &config.hooks.post_worktree,
        path,
        &[
            ("WORKBAY_ROOT", workspace.root.display().to_string()),
            ("WORKBAY_NAME", workspace.name().to_owned()),
            ("WORKBAY_REPO", repo.to_owned()),
            ("WORKBAY_BRANCH", branch.to_owned()),
            ("WORKBAY_WORKTREE", path.display().to_string()),
        ],
    );
}

/// Creates the worktree for a branch: checks out the branch if it exists here or on
/// `origin`, or creates it from `start` (or `--base`). Returns its path and branch.
fn check_out_branch(
    workspace: &Workspace,
    config: &Config,
    main: &Path,
    args: &WorktreeNewArgs,
    repo: &str,
    requested: &str,
) -> Result<(PathBuf, String)> {
    let repo_worktrees = workspace.worktrees_dir().join(repo);
    let (branch, slug) = branch_and_slug(workspace, config, main, requested)?;
    let path = repo_worktrees.join(&slug);
    ensure_free(workspace, &path)?;
    fs::create_dir_all(&repo_worktrees)?;
    let upstream = format!("origin/{branch}");
    let start: String;
    let checkout = if git::ref_exists(main, &format!("refs/heads/{branch}")) {
        Checkout::Existing { branch: &branch }
    } else if git::ref_exists(main, &format!("refs/remotes/{upstream}")) {
        Checkout::Track {
            branch: &branch,
            upstream: &upstream,
        }
    } else {
        // Only a new branch needs a start point: an existing one checks out whatever the
        // remote's default branch is up to.
        start = match args.base.as_deref() {
            Some(base) => base.to_owned(),
            None => start_point(workspace, main, repo)?,
        };
        Checkout::NewBranch {
            branch: &branch,
            start: &start,
        }
    };
    if args.base.is_some() && !matches!(checkout, Checkout::NewBranch { .. }) {
        ui::warn(format_args!(
            "{branch} already exists, so --base was ignored"
        ));
    }
    let created = matches!(checkout, Checkout::NewBranch { .. });
    let upstream_exists = git::ref_exists(main, &format!("refs/remotes/{upstream}"));
    git::add_worktree(main, &path, checkout)?;
    // Worktree files pre-approve pushing a branch wb created, never one that existed
    // (a shared branch, or someone else's), so remember which this was.
    // Always written, so a branch that existed never inherits the record of an earlier
    // worktree at the same path.
    let value = if created { branch.as_str() } else { "" };
    let _ = records::set(workspace, repo, records::CREATED, &path, value);
    match (created, upstream_exists) {
        // A repo with no remote (`wb repo new`) has nowhere to push yet.
        (true, _) if !git::has_remote(main) => ui::note(format_args!(
            "created worktree for {branch}, a new branch; {repo} has no remote yet, so push \
             once it's connected (`wb repo add <url> --name {repo}`)"
        )),
        // A new branch has no upstream yet, so a plain `git push` fails the first time.
        (true, _) => ui::note(format_args!(
            "created worktree for {branch}, a new branch; push it the first time with \
             `git push -u origin {}`",
            shell::word(&branch)
        )),
        (false, true) => ui::note(format_args!(
            "created worktree for the existing branch {branch} (tracking origin/{branch})"
        )),
        (false, false) => ui::note(format_args!(
            "created worktree for the existing branch {branch}"
        )),
    }
    Ok((path, branch))
}

/// Writes the template's worktree files. A failure leaves the worktree usable.
fn write_worktree_files(
    workspace: &Workspace,
    config: &Config,
    repo: &str,
    branch: &str,
    path: &Path,
) {
    let target = worktree_files::Target { repo, branch, path };
    let result = worktree_files::Renderer::for_workspace(workspace, config).and_then(|renderer| {
        worktree_files::install(workspace, &renderer, &target, worktree_files::Mode::Write)
    });
    match result {
        Ok(written) => {
            // From the workspace root: the root has a .claude/ of its own.
            let dir = workspace.relative(path);
            for file in written {
                ui::note(format_args!("wrote {dir}/{file}"));
            }
        }
        Err(err) => ui::warn(format_args!("couldn't write the worktree files: {err:#}")),
    }
}

fn find_plan(workspace: &Workspace, query: &str) -> Result<plans::Plan> {
    let found = plan::find(workspace, query)?;
    if !found.is_open() {
        ui::warn(format_args!(
            "notes/plans/{} is {}; recording the worktree anyway",
            found.file_name,
            found.status()
        ));
    }
    Ok(found)
}

/// Adds the worktree to the plan's `repos:` block and sets `updated`. A failure leaves
/// the worktree in place and says what to record by hand.
fn record_in_plan(
    workspace: &Workspace,
    found: &plans::Plan,
    repo: &str,
    branch: &str,
    relative: &str,
) {
    let mut added = false;
    // Starting work on a draft plan makes it active. Other statuses are the plan's own.
    let activate = found.meta.status.as_deref() == Some("draft");
    let result = plan::edit(workspace, found, |text| {
        let text = match plans::add_repo(text, repo, branch, relative)? {
            Some(text) => {
                added = true;
                text
            }
            None if activate => text.to_owned(),
            None => return Ok(text.to_owned()),
        };
        let text = if activate {
            plans::set_field(&text, "status", "active")?
        } else {
            text
        };
        plans::set_field(&text, "updated", &plans::today())
    });
    let name = &found.file_name;
    match result {
        Ok(()) if added => {
            // The worktree's commits so far predate the claim. Recording its HEAD as
            // logged makes every later commit count as unlogged, even one made the day the
            // plan was created, which the dates alone can't tell apart from its first log
            // entry.
            plan_state::record_claimed(workspace, found, repo, &workspace.root.join(relative));
            if activate {
                ui::note(format_args!(
                    "recorded it in notes/plans/{name}, and marked it active (it was a draft)"
                ));
            } else {
                ui::note(format_args!("recorded it in notes/plans/{name}"));
            }
            ui::note(format_args!(
                "log progress with `wb plan note {} \"<what happened, what's next>\"`",
                name.trim_end_matches(".md")
            ));
        }
        Ok(()) if activate => ui::note(format_args!(
            "notes/plans/{name} already records it; marked it active (it was a draft)"
        )),
        Ok(()) => ui::note(format_args!("notes/plans/{name} already records it")),
        Err(err) => {
            ui::warn(format_args!("{err:#}"));
            ui::note(format_args!(
                "add it to the `repos:` block of notes/plans/{name} by hand: \
                 repo={repo} branch={branch} worktree={relative}"
            ));
        }
    }
}

/// The branch to check out and the worktree directory name. Existing branches are used
/// as is; new ones get the branch prefix.
fn branch_and_slug(
    workspace: &Workspace,
    config: &Config,
    main: &Path,
    requested: &str,
) -> Result<(String, String)> {
    let exists = git::ref_exists(main, &format!("refs/heads/{requested}"))
        || git::ref_exists(main, &format!("refs/remotes/origin/{requested}"));
    if exists {
        return Ok((requested.to_owned(), slugify(requested)));
    }
    let prefix = branch_prefix(workspace, config)?;
    if prefix.is_empty() {
        return Ok((requested.to_owned(), slugify(requested)));
    }
    let prefix_slash = format!("{prefix}/");
    let topic = requested.strip_prefix(&prefix_slash).unwrap_or(requested);
    Ok((format!("{prefix_slash}{topic}"), slugify(topic)))
}

/// Your prefix for new branches (see `Config::branch_prefix_for`).
fn branch_prefix(workspace: &Workspace, config: &Config) -> Result<String> {
    let prefix =
        config.branch_prefix_for(worktree_files::recorded_prefix(workspace)?.as_deref())?;
    match prefix.source {
        PrefixSource::None => config::warn_no_prefix(),
        // The recorded prefix is whoever created the workspace's: borrowing it would put
        // your branches in their namespace, and an unprefixed branch breaks the convention.
        PrefixSource::Workspace => bail!(
            "you have no branch prefix of your own, and this workspace's branches are \
             prefixed ('{}/' was recorded when it was created, maybe by someone else); set \
             yours with `wb config set branch_prefix <you>` (or log in to gh), then rerun",
            prefix.value
        ),
        _ => {}
    }
    Ok(prefix.value)
}

fn slugify(branch: &str) -> String {
    branch.replace('/', "-")
}

fn ensure_free(workspace: &Workspace, path: &Path) -> Result<()> {
    if path.exists() {
        bail!("{} already exists", workspace.relative(path));
    }
    Ok(())
}

/// Copies gitignored files like `.env` from the main clone, since a fresh worktree
/// doesn't have them. Only ignored files: an untracked-but-not-ignored file would show
/// up as uncommitted work.
fn copy_ignored_files(main: &Path, worktree: &Path, config: &Config) -> Result<()> {
    if config.worktree.copy.is_empty() || config.worktree.copy_depth == 0 {
        return Ok(());
    }
    let patterns = name_patterns(&config.worktree.copy)?;
    let mut candidates = Vec::new();
    find_files(
        main,
        main,
        1,
        config.worktree.copy_depth,
        &patterns,
        &mut candidates,
    )?;
    for relative in git::ignored(main, &candidates)? {
        if let Err(err) = workspace::reject_symlinks(worktree, Path::new(&relative)) {
            ui::warn(format_args!("didn't copy {relative}: {err:#}"));
            continue;
        }
        let target = worktree.join(&relative);
        if target.exists() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(main.join(&relative), &target)
            .with_context(|| format!("couldn't copy {relative}"))?;
        ui::note(format_args!("copied {relative}"));
    }
    Ok(())
}

fn name_patterns(patterns: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(
            Glob::new(pattern)
                .with_context(|| format!("invalid pattern '{pattern}' in worktree.copy"))?,
        );
    }
    Ok(builder.build()?)
}

fn find_files(
    base: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    patterns: &GlobSet,
    found: &mut Vec<String>,
) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if file_type.is_dir() {
            if depth < max_depth && name != ".git" && name != "node_modules" {
                find_files(base, &path, depth + 1, max_depth, patterns, found)?;
            }
        } else if file_type.is_file() && patterns.is_match(&name) {
            let relative = path
                .strip_prefix(base)
                .expect("walked paths are under the base");
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn install_dependencies(worktree: &Path, config: &Config, args: &WorktreeNewArgs) -> Result<()> {
    let Some(command) = config.install_command(worktree) else {
        return Ok(());
    };
    let run = if args.install {
        true
    } else if args.no_install {
        false
    } else {
        match config.worktree.install {
            InstallMode::Always => true,
            InstallMode::Never => return Ok(()),
            InstallMode::Suggest => false,
        }
    };
    if run {
        ui::note(format_args!("running: {command}"));
        process::run_visible(
            Command::new("sh")
                .arg("-c")
                .arg(&command)
                .current_dir(worktree),
        )?;
    } else if !args.no_install {
        ui::note(format_args!(
            "dependencies aren't installed; run `{command}` in the worktree (or pass --install)"
        ));
    }
    Ok(())
}

fn remove(workspace: &Workspace, repo: &str, target: &str, force: bool) -> Result<()> {
    let main = workspace.require_clone(repo)?;
    let direct = workspace.worktrees_dir().join(repo).join(target);
    let path: PathBuf = if direct.is_dir() {
        direct
    } else {
        // Accept a branch name too: find the worktree that has it checked out.
        git::worktrees(&main)?
            .into_iter()
            .skip(1)
            .find(|worktree| worktree.branch.as_deref() == Some(target))
            .map(|worktree| worktree.path)
            .with_context(|| {
                format!("no worktree '{target}' for {repo} (see `wb worktree ls {repo}`)")
            })?
    };
    if same_path(&path, &main) {
        bail!("refusing to remove the main clone of {repo}");
    }
    let safety = if force {
        Safety::Force
    } else {
        Safety::KeepWork
    };
    remove_checked(workspace, repo, &main, &path, safety)
}

/// What `remove_checked` may throw away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Safety {
    /// Refuse with uncommitted changes or commits on no remote.
    KeepWork,
    /// Refuse with uncommitted changes only: the commits are known to be merged (a
    /// squash-merged pull request whose head is this worktree's HEAD).
    KeepChanges,
    /// Remove regardless.
    Force,
}

/// Removes the worktree at `path` (not a main clone), refusing as `safety` says, then
/// deletes its branch if git considers it merged.
pub fn remove_checked(
    workspace: &Workspace,
    repo: &str,
    main: &Path,
    path: &Path,
    safety: Safety,
) -> Result<()> {
    let branch = git::current_branch(path)?;
    let label = branch
        .clone()
        .unwrap_or_else(|| "the detached worktree".to_owned());
    if safety != Safety::Force {
        let changes = git::change_count(path, git::Untracked::Include)?;
        if changes > 0 {
            bail!(
                "{label} has {}; commit them or pass --force",
                ui::count(changes, "uncommitted change", "uncommitted changes")
            );
        }
    }
    // With no remote there's nowhere to push; the branch outlives the worktree unless git
    // considers it merged, so nothing is lost. A detached HEAD has no branch to keep it.
    if safety == Safety::KeepWork && !git::has_remote(path) && !git::head_on_a_branch(path) {
        bail!(
            "{label} has commits not on any branch (its HEAD is detached, and the repo has no \
             remote); put them on a branch (`git switch -c <name>`), or pass --force"
        );
    }
    if safety == Safety::KeepWork && git::has_remote(path) {
        let unpushed = git::unpushed_commits(path)?;
        if unpushed > 0 {
            bail!(
                "{label} has {} not on any remote; push them or pass --force",
                ui::count(unpushed, "commit", "commits")
            );
        }
    }

    let relative = workspace.relative(path);
    // While the path still exists (records are keyed by it).
    let _ = records::set(workspace, repo, records::CREATED, path, "");
    let shell_inside = env::current_dir().is_ok_and(|cwd| is_within(&cwd, path));
    let files_key = worktree_files::key(workspace, repo, path);
    git::remove_worktree(
        main,
        path,
        if safety == Safety::Force {
            git::Force::Yes
        } else {
            git::Force::No
        },
    )?;
    ui::note(format_args!("removed worktree {relative}"));
    if let Some(key) = &files_key {
        worktree_files::forget(workspace, repo, key);
    }
    if let Some(branch) = &branch {
        // A safe delete keeps branches git doesn't consider merged (e.g. squash merges).
        // git also deletes a branch that's only pushed, so say which it was: "merged" only
        // when the default branch has it.
        let merged_into = git::default_branch(main).ok().filter(|default| {
            let remote = format!("origin/{default}");
            let target = if git::ref_exists(main, &format!("refs/remotes/{remote}")) {
                remote
            } else {
                default.clone()
            };
            // The full ref: a tag with the branch's name would win otherwise.
            git::is_ancestor(main, &format!("refs/heads/{branch}"), &target)
        });
        let upstream = git::upstream(main, branch);
        // In the default branch (even one the main clone hasn't fast-forwarded to yet):
        // nothing is lost.
        let deleted = if merged_into.is_some() {
            git::delete_branch(main, branch)
        } else {
            git::delete_branch_if_merged(main, branch)
        };
        if deleted {
            match (merged_into, upstream) {
                (Some(default), Some(upstream))
                    if git::ref_exists(main, &format!("refs/remotes/{upstream}")) =>
                {
                    // The upstream names the remote and the branch there, which can
                    // differ from the local one.
                    let (remote, remote_branch) = upstream
                        .split_once('/')
                        .unwrap_or(("origin", upstream.as_str()));
                    ui::note(format_args!(
                        "deleted local branch {branch} (merged into {default}); {upstream} is \
                         still on the remote: `git push {} --delete {}` removes it",
                        shell::word(remote),
                        shell::word(remote_branch)
                    ));
                }
                (Some(default), _) => ui::note(format_args!(
                    "deleted local branch {branch} (merged into {default})"
                )),
                (None, Some(upstream)) => ui::note(format_args!(
                    "deleted local branch {branch} (not merged; it's still on {upstream})"
                )),
                (None, None) => ui::note(format_args!("deleted local branch {branch}")),
            }
        } else {
            ui::note(format_args!(
                "kept local branch {branch} (delete it with `git branch -D` once you're sure)"
            ));
        }
    }
    let _ = fs::remove_dir(workspace.worktrees_dir().join(repo));
    if shell_inside {
        shell::request_cd(&workspace.root)?;
    }
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn is_within(path: &Path, dir: &Path) -> bool {
    match (fs::canonicalize(path), fs::canonicalize(dir)) {
        (Ok(path), Ok(dir)) => path.starts_with(dir),
        _ => false,
    }
}

#[derive(Serialize)]
struct Listed {
    repo: String,
    branch: Option<String>,
    path: String,
    plan: Option<String>,
}

fn list(workspace: &Workspace, repo: Option<&str>, json: bool) -> Result<()> {
    let repos = match repo {
        Some(repo) => {
            workspace.require_clone(repo)?;
            vec![repo.to_owned()]
        }
        None => workspace.cloned_repos()?,
    };
    let plans = plans::load_all(&workspace.root)?;
    let mut listed = Vec::new();
    for repo in &repos {
        for worktree in git::worktrees(&workspace.repo_dir(repo))?
            .into_iter()
            .skip(1)
        {
            let path = workspace.relative(&worktree.path);
            listed.push(Listed {
                repo: repo.clone(),
                plan: plans::owner(&plans, repo, &path, worktree.branch.as_deref()),
                branch: worktree.branch,
                path,
            });
        }
    }
    if json {
        json::print_list("worktrees", &listed)?;
        return Ok(());
    }
    if listed.is_empty() {
        ui::note("no worktrees yet; create one with `wb worktree new <repo> <topic>`");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = listed
        .into_iter()
        .map(|row| {
            vec![
                row.repo,
                row.branch.unwrap_or_else(|| "(detached)".to_owned()),
                row.path,
                row.plan.unwrap_or_else(|| "-".to_owned()),
            ]
        })
        .collect();
    anstream::print!("{}", ui::table(&["REPO", "BRANCH", "PATH", "PLAN"], &rows));
    Ok(())
}
