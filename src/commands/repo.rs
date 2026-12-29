//! `wb repo`: the repos a workspace uses.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::cli::RepoCommand;
use crate::commands::vars;
use crate::config::Config;
use crate::manifest::Repo;
use crate::workspace::Workspace;
use crate::{git, hooks, json, manifest, plans, shell, ui, workspace};

pub fn run(command: &RepoCommand) -> Result<()> {
    let workspace = Workspace::discover()?;
    match command {
        RepoCommand::Add { url, name, why } => {
            add(&workspace, url, name.as_deref(), why.as_deref())
        }
        RepoCommand::New { name, why } => new(&workspace, name, why.as_deref()),
        RepoCommand::List { json } => list(&workspace, *json),
        RepoCommand::Remove { name, force } => remove(&workspace, name, *force),
    }
}

/// `wb repo new`: a repo nobody has created yet, local until it has a remote. wb never
/// creates the remote: where code is hosted is the user's choice.
fn new(workspace: &Workspace, name: &str, why: Option<&str>) -> Result<()> {
    vars::validate_name("repo", name)?;
    // Everything that can fail without side effects first, so a failure creates nothing.
    let config = Config::load()?;
    let relative = Path::new("repos").join(name);
    workspace::reject_symlinks(&workspace.root, &relative)?;
    let dest = workspace.repo_dir(name);
    if workspace.manifest.repo(name).is_some() {
        bail!("'{name}' is already in workbay.toml (`wb sync` clones it if it isn't here)");
    }
    if fs::symlink_metadata(&dest).is_ok() {
        bail!("repos/{name} already exists; pick another name");
    }
    fs::create_dir_all(workspace.repos_dir())?;
    let branch = git::init_default_branch();
    let created = git::init_on(&dest, &branch).and_then(|()| {
        // Before the first commit, so a scaffold is in it and every worktree has it.
        hooks::run(
            "post_repo_new",
            &config.hooks.post_repo_new,
            &dest,
            &[
                ("WORKBAY_ROOT", workspace.root.display().to_string()),
                ("WORKBAY_NAME", workspace.name().to_owned()),
                ("WORKBAY_REPO", name.to_owned()),
            ],
        );
        git::first_commit(&dest)
    });
    let recorded = created.and_then(|()| {
        manifest::upsert_repo(
            &workspace.manifest_path(),
            &Repo {
                name: name.to_owned(),
                url: String::new(),
                default_branch: branch.clone(),
                why: why.map(|why| why.trim().to_owned()).unwrap_or_default(),
            },
        )
    });
    if let Err(err) = recorded {
        // Half made: nothing worth keeping, and it would block a second try.
        let _ = fs::remove_dir_all(&dest);
        return Err(err);
    }
    ui::note(format_args!(
        "created repos/{name} on {branch}, local only: it has no remote yet, so its commits \
         exist only on this machine"
    ));
    ui::note(format_args!(
        "create an empty repo for it wherever you host code (no README, license, or \
         .gitignore; an agent asks the user to), then connect it: `wb repo add <url> --name \
         {name}`"
    ));
    ui::note(format_args!(
        "commit it: `{}`",
        plans::commit_command(
            manifest::FILE_NAME,
            "workspace",
            &format!("new repo {name}")
        )
    ));
    println!("{}", dest.display());
    Ok(())
}

/// `wb repo add <url> --name <name>` for a repo `wb repo new` started: records the URL
/// and sets `origin`. It never pushes: the user (or an agent, with their yes) does. A
/// remote it can't reach, or one with history of its own, leaves everything as it was.
fn connect(
    workspace: &Workspace,
    recorded: &Repo,
    url: &str,
    why: Option<&str>,
    dest: &Path,
) -> Result<()> {
    let name = &recorded.name;
    // An `origin` someone already pointed at this URL (to push by hand) is fine.
    let added = match git::remote_url(dest, "origin") {
        Some(existing) if existing == url => false,
        Some(existing) => bail!(
            "repos/{name}'s origin is {}, not {}; fix one of them first",
            git::display_url(&existing),
            git::display_url(url)
        ),
        None => {
            git::add_remote(dest, "origin", url)?;
            true
        }
    };
    let undo = |err: anyhow::Error| {
        if added {
            let _ = git::remove_remote(dest, "origin");
        }
        err
    };
    git::fetch(dest).map_err(|err| {
        undo(err.context(format!(
            "couldn't reach {} (check the URL, and that the repo exists)",
            git::display_url(url)
        )))
    })?;
    // A host that started the repo with a README: pushing would be rejected, and
    // worktrees would start from the host's commit, not ours. Our own history, pushed by
    // hand, is fine.
    let foreign = git::remote_branches(dest)
        .iter()
        .any(|branch| git::has_commits_beyond_branches(dest, branch));
    if foreign {
        return Err(undo(anyhow::anyhow!(
            "{} already has commits of its own; create the repo empty on your host (no README \
             or license), or push repos/{name}'s history there yourself and run this again",
            git::display_url(url)
        )));
    }
    // The branch `wb repo new` started on, not whatever the host made its default (a
    // task branch pushed first, say); remembered as the remote's default, so it's never
    // guessed later.
    let recorded_default = Some(recorded.default_branch.clone())
        .filter(|branch| !branch.is_empty())
        .filter(|branch| git::ref_exists(dest, &format!("refs/heads/{branch}")));
    let default_branch = match recorded_default {
        Some(branch) => branch,
        None => git::default_branch(dest).map_err(undo)?,
    };
    git::set_origin_head(dest, &default_branch).map_err(undo)?;
    let why = why
        .map(str::trim)
        .filter(|why| !why.is_empty())
        .map_or_else(|| recorded.why.clone(), str::to_owned);
    manifest::upsert_repo(
        &workspace.manifest_path(),
        &Repo {
            url: url.to_owned(),
            default_branch: default_branch.clone(),
            why,
            ..recorded.clone()
        },
    )
    .map_err(undo)?;
    ui::note(format_args!(
        "connected repos/{name} to {}, and recorded it in workbay.toml",
        git::display_url(url)
    ));
    if Path::new(url).is_absolute() {
        ui::warn(format_args!(
            "workbay.toml records {name}'s URL as a local path, {url}; teammates who clone the \
             workspace won't have it, so prefer the repo's shared URL"
        ));
    }
    // Publishing it: the default branch first (what pull requests target), then the
    // branches already worked on.
    ui::note(format_args!(
        "push it the first time: `git -C repos/{name} push -u origin {}`",
        shell::word(&default_branch)
    ));
    for worktree in git::worktrees(dest).unwrap_or_default().iter().skip(1) {
        if let Some(branch) = &worktree.branch {
            ui::note(format_args!(
                "and its worktree's branch: `git -C {} push -u origin {}`",
                shell::word(&workspace.relative(&worktree.path)),
                shell::word(branch)
            ));
        }
    }
    ui::note(format_args!(
        "commit workbay.toml: `{}`",
        plans::commit_command(
            manifest::FILE_NAME,
            "workspace",
            &format!("connect repo {name}")
        )
    ));
    Ok(())
}

/// Whether `wb repo add <url>` connects the clone at `dest` rather than cloning or
/// updating the reason: a repo `wb repo new` started (no URL recorded, and no origin or
/// this one), or one whose URL a teammate recorded and this clone has no origin for.
fn connects(recorded: &Repo, dest: &Path, url: &str) -> bool {
    // With no URL recorded, always: `connect` says what to do about another origin.
    dest.join(".git").exists()
        && (recorded.url.is_empty()
            || (recorded.url == url && git::remote_url(dest, "origin").is_none()))
}

/// Clones a repo for `wb repo add`, saying what to check when it fails.
fn clone(url: &str, dest: &Path, name: &str, listed: bool) -> Result<()> {
    git::clone(url, dest, false).with_context(|| {
        format!(
            "couldn't clone {} (check the URL or path, and that you can reach it)",
            git::display_url(url)
        )
    })?;
    // An empty repo has no default branch to learn, and nothing to branch from.
    if !git::has_commits(dest) {
        let _ = fs::remove_dir_all(dest);
        // Listed already: someone started it with `wb repo new` and hasn't pushed it.
        if listed {
            bail!(
                "{} hasn't been pushed to yet; ask whoever started {name} to push its default \
                 branch, then run this again",
                git::display_url(url)
            );
        }
        bail!(
            "{} is empty; start it here with `wb repo new {name}`, then connect it with \
             `wb repo add <url> --name {name}`",
            git::display_url(url)
        );
    }
    Ok(())
}

fn add(workspace: &Workspace, url: &str, name: Option<&str>, why: Option<&str>) -> Result<()> {
    let named = name.is_some();
    let name = match name {
        Some(name) => name.to_owned(),
        None => name_from_url(url)
            .with_context(|| format!("can't tell a repo name from '{url}'; pass --name"))?,
    };
    vars::validate_name("repo", &name)?;
    let dest = workspace.repo_dir(&name);
    // Store local paths absolute, so `wb sync` works from anywhere.
    let given = url;
    let local = Path::new(url).exists();
    let url = match fs::canonicalize(url) {
        Ok(path) if local => path.display().to_string(),
        _ => url.to_owned(),
    };
    // Adding a repo that's already in the workspace updates its reason, and clones it if
    // it isn't cloned here yet (a teammate added it, say).
    let recorded = workspace.manifest.repo(&name);
    // Written to below (a clone, or a remote): never through a symlink.
    workspace::reject_symlinks(&workspace.root, &Path::new("repos").join(&name))?;
    // Started with `wb repo new`: connect it to the remote just created for it, also when
    // a teammate already recorded that URL and this clone has no origin yet.
    if let Some(recorded) = recorded.filter(|r| connects(r, &dest, &url)) {
        return connect(workspace, recorded, &url, why, &dest);
    }
    if let Some(recorded) = recorded.filter(|_| dest.exists()) {
        if !recorded.url.is_empty() && recorded.url != url {
            bail!(
                "'{name}' is already in the workspace with another URL ({}); pass --name to add this one under another name",
                recorded.url
            );
        }
        let Some(why) = why.filter(|why| !why.trim().is_empty()) else {
            bail!(
                "'{name}' is already in the workspace; pass --why \"<reason>\" to record why it's needed"
            );
        };
        manifest::upsert_repo(
            &workspace.manifest_path(),
            &Repo {
                why: why.trim().to_owned(),
                ..recorded.clone()
            },
        )?;
        ui::note(format_args!(
            "updated the reason for {name} in workbay.toml"
        ));
        return Ok(());
    }
    if dest.exists() {
        bail!(
            "repos/{name} already exists but isn't in workbay.toml; move it away, or pass --name to add the repo under another name"
        );
    }

    // An empty URL is a repo `wb repo new` started elsewhere: this adds its URL.
    if let Some(recorded) = recorded
        && !recorded.url.is_empty()
        && recorded.url != url
    {
        bail!(
            "'{name}' is already in the workspace with another URL ({}); pass --name to add this one under another name",
            recorded.url
        );
    }

    fs::create_dir_all(workspace.repos_dir())?;
    clone(&url, &dest, &name, recorded.is_some())?;
    let default_branch = git::default_branch(&dest)?;
    let why = why
        .map(|why| why.trim().to_owned())
        .or_else(|| recorded.map(|recorded| recorded.why.clone()))
        .unwrap_or_default();
    manifest::upsert_repo(
        &workspace.manifest_path(),
        &Repo {
            name: name.clone(),
            url: url.clone(),
            default_branch: default_branch.clone(),
            why: why.clone(),
        },
    )?;
    ui::note(format_args!(
        "cloned {name} (default branch: {default_branch}) and added it to workbay.toml"
    ));
    if local {
        ui::warn(format_args!(
            "workbay.toml records {name}'s URL as a local path, {url}; teammates who clone the \
             workspace won't have it, so prefer the repo's shared URL"
        ));
    }
    ui::note(format_args!(
        "commit it: `{}`",
        plans::commit_command(
            manifest::FILE_NAME,
            "workspace",
            &format!("add repo {name}")
        )
    ));
    if why.is_empty() {
        why_tip(given, &name, named);
    }
    println!("{}", dest.display());
    Ok(())
}

/// After adding a repo with no reason: how to record one.
fn why_tip(given: &str, name: &str, named: bool) {
    ui::note(format_args!(
        "tip: record why the workspace needs it: `wb repo add {}{} --why \"<reason>\"`",
        shell::word(given),
        if named && name_from_url(given).as_deref() != Some(name) {
            format!(" --name {name}")
        } else {
            String::new()
        }
    ));
}

/// The repo name a URL implies: the last path segment, minus `.git`.
fn name_from_url(url: &str) -> Option<String> {
    let trimmed = url.trim_end_matches(['/', '\\']);
    let last = trimmed.rsplit(['/', ':', '\\']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty()).then(|| name.to_owned())
}

#[derive(Serialize)]
struct Listed<'a> {
    #[serde(flatten)]
    repo: &'a Repo,
    cloned: bool,
}

fn list(workspace: &Workspace, json: bool) -> Result<()> {
    let repos = &workspace.manifest.repos;
    if json {
        let listed: Vec<Listed<'_>> = repos
            .iter()
            .map(|repo| Listed {
                repo,
                cloned: workspace.repo_dir(&repo.name).join(".git").exists(),
            })
            .collect();
        json::print_list("repos", &listed)?;
        return Ok(());
    }
    if repos.is_empty() {
        ui::note("no repos yet; add one with `wb repo add <url>`");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = repos
        .iter()
        .map(|repo| {
            let cloned = workspace.repo_dir(&repo.name).join(".git").exists();
            vec![
                repo.name.clone(),
                if repo.default_branch.is_empty() {
                    "-".to_owned()
                } else {
                    repo.default_branch.clone()
                },
                match (cloned, repo.url.is_empty()) {
                    (true, false) => "yes".to_owned(),
                    (true, true) => "yes, local only (no remote)".to_owned(),
                    (false, false) => "no (run `wb sync`)".to_owned(),
                    (false, true) => "no (not published yet)".to_owned(),
                },
                if repo.why.is_empty() {
                    "-".to_owned()
                } else {
                    repo.why.clone()
                },
            ]
        })
        .collect();
    anstream::print!(
        "{}",
        ui::table(&["NAME", "DEFAULT", "CLONED", "WHY"], &rows)
    );
    Ok(())
}

fn remove(workspace: &Workspace, name: &str, force: bool) -> Result<()> {
    vars::validate_name("repo", name)?;
    let dir = workspace.repo_dir(name);
    let in_manifest = workspace.manifest.repo(name).is_some();
    if !in_manifest && !dir.exists() {
        bail!("no repo named '{name}' in workbay.toml or repos/");
    }
    if dir.join(".git").exists() {
        let worktrees = git::worktrees(&dir)?;
        let extra: Vec<String> = worktrees
            .iter()
            .skip(1)
            .map(|w| workspace.relative(&w.path))
            .collect();
        if !extra.is_empty() {
            bail!(
                "{name} still has worktrees: {}; remove them first with `wb worktree rm {name} <worktree>`",
                extra.join(", ")
            );
        }
        if !force {
            let changes = git::change_count(&dir, git::Untracked::Include)?;
            if changes > 0 {
                bail!(
                    "repos/{name} has {}; commit them or pass --force",
                    ui::count(changes, "uncommitted change", "uncommitted changes")
                );
            }
            // With no remote, nothing anywhere else has its commits.
            if !git::has_remote(&dir) {
                bail!(
                    "repos/{name} has no remote, so its commits exist only here; push it \
                     somewhere first (`wb repo add <url> --name {name}` connects it), or pass \
                     --force to delete them"
                );
            }
            let unpushed = git::unpushed_branch_commits(&dir)?;
            if unpushed > 0 {
                bail!(
                    "repos/{name} has {} not on any remote; push them or pass --force",
                    ui::count(unpushed, "commit", "commits")
                );
            }
        }
    }
    if dir.exists() {
        fs::remove_dir_all(&dir).with_context(|| format!("couldn't delete {}", dir.display()))?;
        ui::note(format_args!("deleted repos/{name}"));
    }
    if manifest::remove_repo(&workspace.manifest_path(), name)? {
        ui::note(format_args!("removed {name} from workbay.toml"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_urls() {
        for (url, name) in [
            ("https://github.com/org/app.git", "app"),
            ("https://github.com/org/app", "app"),
            ("https://github.com/org/app/", "app"),
            ("git@github.com:org/app.git", "app"),
            ("git@host:app.git", "app"),
            ("/srv/git/app.git", "app"),
            ("../app", "app"),
        ] {
            assert_eq!(name_from_url(url).as_deref(), Some(name), "{url}");
        }
        assert_eq!(name_from_url("https://host/.git"), None);
    }
}
