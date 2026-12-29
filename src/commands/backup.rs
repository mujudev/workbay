//! `wb backup`: push the workspace to its remote. The first time, when there's no
//! remote, create a GitHub repo for it (private by default) with gh.

use std::path::{Component, Path, PathBuf};

use anyhow::{Result, bail};

use crate::cli::BackupArgs;
use crate::commands::vars;
use crate::config::Config;
use crate::workspace::Workspace;
use crate::{git, github, ui};

pub fn run(args: &BackupArgs) -> Result<()> {
    let workspace = Workspace::discover()?;
    let config = Config::load()?;
    push_or_create(&workspace, &config, args.name.as_deref())
}

/// Pushes to `origin`, or creates the GitHub repo (named `name`, default the workspace
/// name) and pushes to it.
pub fn push_or_create(workspace: &Workspace, config: &Config, name: Option<&str>) -> Result<()> {
    let root = &workspace.root;
    if !git::has_commits(root) {
        bail!("the workspace has no commits yet; commit first");
    }
    if let Some(url) = git::remote_url(root, "origin") {
        if name.is_some() {
            bail!(
                "the workspace already has a remote ({url}); --name only applies when creating one"
            );
        }
        ui::note(format_args!("pushing to {}", tidy_path(&url)));
        return git::push(root).map_err(|err| {
            // Rejected because a teammate pushed workspace commits this clone doesn't have?
            // git's own message went to the terminal, so ask the remote.
            let behind = git::fetch(root).is_ok()
                && git::count_commits(root, "HEAD..@{upstream}").is_ok_and(|n| n > 0);
            if behind {
                err.context(
                    "the remote has workspace commits this clone doesn't have: run `wb sync` \
                     (or `git pull --rebase` if your commits and theirs differ), then `wb backup`",
                )
            } else {
                err
            }
        });
    }
    if !github::is_available() {
        bail!(
            "creating a backup repo needs the GitHub CLI, gh (https://cli.github.com); \
             or add a remote yourself with `git remote add origin <url>` and run `wb backup` again"
        );
    }
    let owner = match &config.backup.owner {
        Some(owner) => owner.clone(),
        None => github::login().map_err(|err| {
            err.context(
                "creating a backup repo needs gh logged in (`gh auth login`); or add any git \
                 remote yourself with `git remote add origin <url>` and run `wb backup` again",
            )
        })?,
    };
    let name = name.unwrap_or(workspace.name());
    vars::validate_name("repo", name)?;
    let full_name = format!("{owner}/{name}");
    let visibility = config.backup.visibility.as_str();
    github::create_repo(
        root,
        &full_name,
        visibility,
        &format!("Workspace: {name} (made with workbay)"),
    )?;
    ui::note(format_args!(
        "backed up to https://github.com/{full_name} ({visibility})"
    ));
    Ok(())
}

/// A local remote path without `.` and `..` components (`git clone ../remotes/x` records
/// `/work/../remotes/x`); anything else as is.
fn tidy_path(url: &str) -> String {
    let path = Path::new(url);
    if !path.is_absolute() {
        return url.to_owned();
    }
    let mut tidy = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                tidy.pop();
            }
            Component::CurDir => {}
            other => tidy.push(other),
        }
    }
    tidy.display().to_string()
}
