//! Finding the workspace you're in, and the layout inside it.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use anyhow::{Context, Result, bail};

use crate::commands::vars;
use crate::manifest;
use crate::manifest::Manifest;

/// A workspace: the directory holding `workbay.toml`, and what that file says.
#[derive(Clone, Debug)]
pub struct Workspace {
    pub root: PathBuf,
    pub manifest: Manifest,
}

/// The names of the directories in `dir` that are workspaces, sorted.
fn child_workspaces(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|entry| entry.path().join(manifest::FILE_NAME).is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

impl Workspace {
    /// The workspace containing the current directory.
    pub fn discover() -> Result<Self> {
        let cwd = env::current_dir()?;
        let Some(root) = find_root(&cwd) else {
            // Right after `wb init <name>`, the new workspace is a directory down.
            let children = child_workspaces(&cwd);
            let hint = match children.as_slice() {
                [only] => format!("; there's one in {only}: `cd {}`", crate::shell::word(only)),
                [] => "; create one with `wb init <name>`".to_owned(),
                many => format!("; workspaces here: {} (cd into one)", many.join(", ")),
            };
            bail!(
                "not inside a workspace (no {} in {} or any parent){hint}",
                manifest::FILE_NAME,
                cwd.display()
            );
        };
        Self::open(&root)
    }

    pub fn open(root: &Path) -> Result<Self> {
        let manifest = Manifest::load(&root.join(manifest::FILE_NAME))?;
        Ok(Self {
            root: root.to_path_buf(),
            manifest,
        })
    }

    pub fn name(&self) -> &str {
        &self.manifest.workspace.name
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(manifest::FILE_NAME)
    }

    pub fn repos_dir(&self) -> PathBuf {
        self.root.join("repos")
    }

    /// The main clone of `repo`.
    pub fn repo_dir(&self, repo: &str) -> PathBuf {
        self.repos_dir().join(repo)
    }

    pub fn worktrees_dir(&self) -> PathBuf {
        self.root.join("worktrees")
    }

    pub fn require_clone(&self, repo: &str) -> Result<PathBuf> {
        vars::validate_name("repo", repo)?;
        let dir = self.repo_dir(repo);
        if !dir.join(".git").exists() {
            if self
                .manifest
                .repo(repo)
                .is_some_and(|listed| listed.url.is_empty())
            {
                bail!(
                    "{repo} isn't published yet: it was started with `wb repo new` on another \
                     machine; once it exists on your host, `wb repo add <url> --name {repo}`"
                );
            }
            // Listed but not cloned here: `wb sync` is the fix. Otherwise maybe a typo of a
            // repo the workspace has, a closer match for a short name.
            if self.manifest.repo(repo).is_none() {
                let limit = if repo.chars().count() <= 4 { 1 } else { 2 };
                let mut known: Vec<String> = self.cloned_repos().unwrap_or_default();
                known.extend(self.manifest.repos.iter().map(|r| r.name.clone()));
                let close = known
                    .into_iter()
                    .map(|name| (crate::ui::distance(repo, &name), name))
                    .filter(|(distance, _)| *distance <= limit)
                    .min();
                if let Some((_, name)) = close {
                    bail!("no clone at repos/{repo}; did you mean `{name}`?");
                }
            }
            bail!("no clone at repos/{repo} (add it with `wb repo add <url>`, or run `wb sync`)");
        }
        Ok(dir)
    }

    /// Repo names with a clone under repos/, sorted.
    pub fn cloned_repos(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        let Ok(entries) = fs::read_dir(self.repos_dir()) else {
            return Ok(names);
        };
        for entry in entries {
            let path = entry?.path();
            if path.join(".git").exists()
                && let Some(name) = path.file_name()
            {
                names.push(name.to_string_lossy().into_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    /// `path` relative to the workspace root, with `/` separators, for display and for
    /// matching plan entries. Falls back to the full path outside the workspace.
    pub fn relative(&self, path: &Path) -> String {
        let root = canonical(&self.root);
        let path = canonical(path);
        match path.strip_prefix(&root) {
            Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
            Err(_) => path.to_string_lossy().into_owned(),
        }
    }
}

/// Fails if `relative`, or any directory on the way to it from `root`, is a symlink.
/// Workspaces and worktrees can come from someone else's repo, where a symlink could
/// point workbay's reads and writes at files outside them.
pub fn reject_symlinks(root: &Path, relative: &Path) -> Result<()> {
    let mut path = root.to_path_buf();
    for component in relative.components() {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => bail!(
                "{} is a symlink, and workbay doesn't follow symlinks here",
                path.strip_prefix(root).unwrap_or(&path).display()
            ),
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                return Err(err).with_context(|| format!("couldn't check {}", path.display()));
            }
        }
    }
    Ok(())
}

/// The nearest directory at or above `start` that holds a `workbay.toml`.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(manifest::FILE_NAME).is_file())
        .map(Path::to_path_buf)
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
