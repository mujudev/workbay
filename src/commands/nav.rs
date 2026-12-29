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
        match matches.as_slice() {
            [only] => candidates.push(only.clone()),
            // Several repos have it: name each, rather than guess or suggest it again.
            [_, _, ..] if !workspace.root.join(target).is_dir() => {
                let names: Vec<String> = matches
                    .iter()
                    .map(|dir| {
                        format!(
                            "`{}`",
                            workspace.relative(dir).trim_start_matches("worktrees/")
                        )
                    })
                    .collect();
                bail!(
                    "'{target}' is a worktree in more than one repo: say which, {}",
                    names.join(" or ")
                );
            }
            _ => {}
        }
    }
    // Symlinks are followed: repos/ on another disk is a normal setup, and `wb cd` only
    // prints a path.
    if let Some(dir) = candidates.into_iter().find(|dir| dir.is_dir()) {
        return Ok(dir);
    }
    if let Some(name) = closest_target(workspace, target) {
        bail!("nothing to cd to at '{target}'; did you mean `{name}`?");
    }
    bail!(
        "nothing to cd to at '{target}': not a repo, a <repo>/<worktree>, or a directory in the workspace"
    )
}

/// The repo or worktree `target` probably meant: the only name it starts, or one a typo
/// or two away (one for a short name). Repos, `<repo>/<worktree>`, and bare worktree names.
fn closest_target(workspace: &Workspace, target: &str) -> Option<String> {
    let mut known = Vec::new();
    for repo in workspace.cloned_repos().unwrap_or_default() {
        if let Ok(entries) = std::fs::read_dir(workspace.worktrees_dir().join(&repo)) {
            for entry in entries.filter_map(Result::ok) {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    let worktree = entry.file_name().to_string_lossy().into_owned();
                    known.push(format!("{repo}/{worktree}"));
                    known.push(worktree);
                }
            }
        }
        known.push(repo);
    }
    // Names go into an error message: only plain ones.
    known.retain(|name| {
        name.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
    });
    known.sort();
    known.dedup();
    // What was typed didn't resolve, so suggesting it again would only fail again.
    known.retain(|name| name != target);
    let starts: Vec<&String> = known
        .iter()
        .filter(|name| name.starts_with(target))
        .collect();
    if let [only] = starts.as_slice() {
        return Some((*only).clone());
    }
    let limit = if target.chars().count() <= 4 { 1 } else { 2 };
    known
        .into_iter()
        .map(|name| (ui::distance(target, &name), name))
        .filter(|(distance, _)| *distance <= limit)
        .min()
        .map(|(_, name)| name)
}
