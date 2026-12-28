//! `wb root` and `wb cd`: find your way around a workspace.

use std::io;
use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::cli::CdArgs;
use crate::workspace::Workspace;
use crate::{shell, ui};

pub fn root() -> Result<()> {
    let workspace = Workspace::discover()?;
    println!("{}", workspace.root.display());
    Ok(())
}

pub fn cd(args: &CdArgs) -> Result<()> {
    let workspace = Workspace::discover()?;
    let target = resolve(&workspace, args.target.as_deref().unwrap_or_default())?;
    println!("{}", target.display());
    if !shell::request_cd(&target)? && io::stdout().is_terminal() {
        ui::note(format_args!(
            "to let wb change directory for you, add {}",
            shell::setup_line()
        ));
    }
    Ok(())
}

/// `""` is the root, `<repo>` a main clone, `<repo>/<worktree>` a worktree, and anything
/// else a directory relative to the root.
fn resolve(workspace: &Workspace, target: &str) -> Result<PathBuf> {
    let outside = || {
        anyhow::anyhow!("'{target}' is outside the workspace; `wb cd` only goes to places in it")
    };
    // `..` is resolved against the root, and may not climb out of it.
    let mut parts: Vec<&str> = Vec::new();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(outside)?;
            }
            part => parts.push(part),
        }
    }
    let target = parts.join("/");
    if target.is_empty() {
        return Ok(workspace.root.clone());
    }
    let target = target.as_str();
    let candidates = match target.split_once('/') {
        None => vec![workspace.repo_dir(target), workspace.root.join(target)],
        Some((repo, worktree)) => vec![
            workspace.worktrees_dir().join(repo).join(worktree),
            workspace.root.join(target),
        ],
    };
    let mut candidates = candidates;
    // A bare worktree name, when only one repo has a worktree by that name.
    if !target.contains('/') {
        let matches: Vec<PathBuf> = workspace
            .cloned_repos()
            .unwrap_or_default()
            .iter()
            .map(|repo| workspace.worktrees_dir().join(repo).join(target))
            .filter(|dir| dir.is_dir())
            .collect();
        if let [only] = matches.as_slice() {
            candidates.push(only.clone());
        }
    }
    match candidates.into_iter().find(|dir| dir.is_dir()) {
        // Symlinks are followed: repos/ on another disk is a normal setup, and `wb cd`
        // only prints a path.
        Some(dir) => Ok(dir),
        None => bail!(
            "nothing to cd to at '{target}': not a repo, a <repo>/<worktree>, or a directory in the workspace"
        ),
    }
}
