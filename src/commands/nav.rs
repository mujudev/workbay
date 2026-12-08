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
        ui::note(
            "to let wb change directory for you, add `eval \"$(wb shell-init zsh)\"` (or bash/fish) to your shell's rc file",
        );
    }
    Ok(())
}

/// `""` is the root, `<repo>` a main clone, `<repo>/<worktree>` a worktree, and anything
/// else a directory relative to the root.
fn resolve(workspace: &Workspace, target: &str) -> Result<PathBuf> {
    let target = target.trim_matches('/');
    if target.is_empty() {
        return Ok(workspace.root.clone());
    }
    let candidates = match target.split_once('/') {
        None => vec![workspace.repo_dir(target), workspace.root.join(target)],
        Some((repo, worktree)) => vec![
            workspace.worktrees_dir().join(repo).join(worktree),
            workspace.root.join(target),
        ],
    };
    match candidates.into_iter().find(|dir| dir.is_dir()) {
        Some(dir) => Ok(dir),
        None => bail!(
            "nothing to cd to at '{target}': not a repo, a <repo>/<worktree>, or a directory in the workspace"
        ),
    }
}
