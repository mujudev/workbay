//! Small per-worktree records kept in a clone's `.git/workbay/`, which git ignores and
//! the clone's worktrees share: `logged` (the HEAD each worktree had at its plan's last
//! `wb plan note`) and `reminded` (the HEAD the last hook reminder was about). One file
//! per record, one `<canonical worktree path>\t<value>` line per worktree, so they work
//! for any worktree, wherever it is.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::workspace::{self, Workspace};

pub const LOGGED: &str = "logged";
pub const REMINDED: &str = "reminded";
/// The branch `wb worktree new` created for a worktree (not one that already existed).
pub const CREATED: &str = "created";

/// The record `name` for the worktree at `path` of `repo`, if there is one.
pub fn get(workspace: &Workspace, repo: &str, name: &str, path: &Path) -> Option<String> {
    let key = key(path).ok()?;
    let text = fs::read_to_string(file(workspace, repo, name).ok()?).ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix(&key)?.strip_prefix('\t'))
        .map(str::to_owned)
}

/// Sets the record `name` for the worktree at `path` of `repo` to `value`.
pub fn set(workspace: &Workspace, repo: &str, name: &str, path: &Path, value: &str) -> Result<()> {
    let key = key(path)?;
    if value.contains(['\t', '\n']) {
        bail!("record values can't hold tabs or newlines");
    }
    let file = file(workspace, repo, name)?;
    let mut lines: Vec<String> = fs::read_to_string(&file)
        .unwrap_or_default()
        .lines()
        .filter(|line| {
            line.strip_prefix(&key)
                .is_none_or(|rest| !rest.starts_with('\t'))
        })
        .map(str::to_owned)
        .collect();
    lines.push(format!("{key}\t{value}"));
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = lines.join("\n");
    text.push('\n');
    fs::write(&file, text)?;
    Ok(())
}

/// The worktree's canonical path, which identifies it in a record.
fn key(path: &Path) -> Result<String> {
    let key = path.canonicalize()?.display().to_string();
    if key.contains(['\t', '\n']) {
        bail!("can't record a worktree whose path holds a tab or newline");
    }
    Ok(key)
}

fn file(workspace: &Workspace, repo: &str, name: &str) -> Result<PathBuf> {
    let relative = Path::new("repos")
        .join(repo)
        .join(".git/workbay")
        .join(name);
    workspace::reject_symlinks(&workspace.root, &relative)?;
    Ok(workspace.root.join(relative))
}
