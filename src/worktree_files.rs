//! Worktree files: files a template renders into each worktree (its `worktree/`
//! directory), so a session that starts inside a worktree still finds the workspace.
//! Agents read instructions from the directory they start in, and a worktree is a
//! checkout of its own repo, so the workspace's files above it are easy to miss.
//!
//! The files belong to workbay, not the repo: they're hidden through the main clone's
//! `.git/info/exclude` (shared by all its worktrees), a file the repo tracks is never
//! overwritten, and `wb upgrade` updates them without losing changes made since.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use anyhow::{Context, Result};

use crate::config::{Config, PrefixSource};
use crate::template::{Rendered, Template};
use crate::workspace::Workspace;
use crate::{git, json_merge, records, state, ui, workspace};

const EXCLUDE_HEADER: &str = "# Worktree files written by workbay (see the workspace template)";

/// A worktree to render files for.
pub struct Target<'a> {
    pub repo: &'a str,
    pub branch: &'a str,
    pub path: &'a Path,
}

/// Whether to write files, or only report what would change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Write,
    DryRun,
}

/// The workspace's template, layers, and variables, ready to render worktree files.
pub struct Renderer {
    template: Template,
    layers: Vec<String>,
    vars: BTreeMap<String, toml::Value>,
}

impl Renderer {
    pub fn new(
        template: Template,
        layers: Vec<String>,
        vars: BTreeMap<String, toml::Value>,
    ) -> Self {
        Self {
            template,
            layers,
            vars,
        }
    }

    /// The renderer for the workspace as it was last rendered (`.workbay/state.toml`), with
    /// your branch prefix (see `personal_vars`).
    pub fn for_workspace(workspace: &Workspace, config: &Config) -> Result<Self> {
        let template = Template::load(&workspace.manifest.workspace.template)?;
        let layers =
            template.choose_layers(workspace.manifest.workspace.layers.as_deref(), &[], &[])?;
        let vars = personal_vars(config, recorded_vars(workspace, config)?)?;
        Ok(Self::new(template, layers, vars))
    }

    pub fn render(&self, workspace: &Workspace, target: &Target<'_>) -> Result<Rendered> {
        let mut vars = self.vars.clone();
        // The branch, only when `wb worktree new` created it: settings can pre-approve
        // pushing that, but not a shared branch checked out as is.
        let created = records::get(workspace, target.repo, records::CREATED, target.path)
            .filter(|branch| branch == target.branch)
            .unwrap_or_default();
        for (key, value) in [
            ("workspace_root", workspace.root.display().to_string()),
            ("repo", target.repo.to_owned()),
            ("branch", target.branch.to_owned()),
            ("worktree", workspace.relative(target.path)),
            ("created_branch", created),
        ] {
            vars.insert(key.to_owned(), toml::Value::from(value));
        }
        self.template.render_worktree(&self.layers, &vars)
    }
}

/// The prefix recorded when the workspace was created, if any.
pub fn recorded_prefix(workspace: &Workspace) -> Result<Option<String>> {
    Ok(state::State::load(&workspace.root)?.and_then(|state| {
        state
            .vars
            .get("branch_prefix")
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    }))
}

/// `vars` for worktree files, which are written on each machine: `branch_prefix` is the
/// prefix of whoever runs wb, or empty if they have none of their own (the one in `vars`,
/// which `wb upgrade --var` may have just changed, is the workspace creator's).
pub fn personal_vars(
    config: &Config,
    mut vars: BTreeMap<String, toml::Value>,
) -> Result<BTreeMap<String, toml::Value>> {
    let recorded = vars
        .get("branch_prefix")
        .and_then(toml::Value::as_str)
        .map(str::to_owned);
    let prefix = config.branch_prefix_for(recorded.as_deref())?;
    // Only your own prefix: the recorded one is the workspace creator's, and settings
    // must not pre-approve pushing their branches.
    let value = if prefix.source == PrefixSource::Workspace {
        String::new()
    } else {
        prefix.value
    };
    vars.insert("branch_prefix".to_owned(), toml::Value::from(value));
    Ok(vars)
}

/// The template variables the workspace was rendered with, or for a workspace with no
/// record, the ones `wb init` would use.
pub fn recorded_vars(
    workspace: &Workspace,
    config: &Config,
) -> Result<BTreeMap<String, toml::Value>> {
    let mut vars = match state::State::load(&workspace.root)? {
        Some(state) => state.vars,
        None => config.vars.clone(),
    };
    if !vars.contains_key("name") {
        vars.insert("name".to_owned(), toml::Value::from(workspace.name()));
    }
    if !vars.contains_key("branch_prefix") {
        vars.insert(
            "branch_prefix".to_owned(),
            toml::Value::from(config.resolve_branch_prefix()?),
        );
    }
    Ok(vars)
}

/// Renders and writes the worktree files for `target`. Returns the paths (in the
/// worktree) that were written, or with `Mode::DryRun` would be.
///
/// Like `wb upgrade` for workspace files, it compares three versions: what's in the
/// worktree, what workbay last wrote there (kept in the clone's `.git/workbay/`), and
/// the new rendering. A file nobody changed takes the new version; JSON merges (tools
/// like Claude Code save settings into these files); any other file someone changed is
/// kept, with a warning.
pub fn install(
    workspace: &Workspace,
    renderer: &Renderer,
    target: &Target<'_>,
    mode: Mode,
) -> Result<Vec<String>> {
    let key = key(workspace, target.repo, target.path).with_context(|| {
        format!(
            "{} isn't in the workspace's worktrees/{} directory",
            workspace.relative(target.path),
            target.repo
        )
    })?;
    let files = renderer.render(workspace, target)?.files;
    let mut ours = Vec::new();
    let mut writes = Vec::new();
    for (path, new) in &files {
        let shown = workspace.relative(&target.path.join(path));
        if let Err(err) = workspace::reject_symlinks(target.path, Path::new(path)) {
            ui::warn(format_args!("didn't write {shown}: {err:#}"));
            continue;
        }
        if git::is_tracked(target.path, path) {
            ui::warn(format_args!("didn't write {shown}: the repo tracks it"));
            continue;
        }
        let current = match fs::read(target.path.join(path)) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => {
                ui::warn(format_args!(
                    "didn't write {shown}: couldn't read it: {err}"
                ));
                continue;
            }
        };
        let base = read_baseline(workspace, target.repo, &key, path)?;
        ours.push(path.as_str());
        if let Some(contents) = reconcile(path, &shown, current.as_deref(), base.as_deref(), new) {
            writes.push((path, contents));
        }
    }
    let changed = writes.iter().map(|(path, _)| (*path).clone()).collect();
    if mode == Mode::DryRun || ours.is_empty() {
        return Ok(changed);
    }
    // Exclude first: a file written before its exclude line would show up as a change.
    exclude(workspace, target.repo, &ours)?;
    for (path, contents) in &writes {
        let file = target.path.join(path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&file, contents)
            .with_context(|| format!("couldn't write {}", workspace.relative(&file)))?;
    }
    for path in ours {
        write_baseline(workspace, target.repo, &key, path, &files[path])?;
    }
    Ok(changed)
}

/// What to write over `current`, the file in the worktree: `None` leaves it as it is.
/// `shown` names the file in warnings.
fn reconcile(
    path: &str,
    shown: &str,
    current: Option<&[u8]>,
    base: Option<&[u8]>,
    new: &[u8],
) -> Option<Vec<u8>> {
    let current = match current {
        None => return Some(new.to_vec()),
        Some(current) if current == new => return None,
        Some(current) if Some(current) == base => return Some(new.to_vec()),
        Some(current) => current,
    };
    if Path::new(path).extension().is_some_and(|ext| ext == "json") {
        let parsed = (
            serde_json::from_slice::<serde_json::Value>(current),
            base.map_or(Ok(serde_json::json!({})), serde_json::from_slice),
            serde_json::from_slice::<serde_json::Value>(new),
        );
        if let (Ok(current_json), Ok(base_json), Ok(new_json)) = parsed {
            let merged = json_merge::three_way(&current_json, &base_json, &new_json);
            if !merged.conflicts.is_empty() {
                ui::warn(format_args!(
                    "kept your values at {} in {shown}: the template changed them too",
                    merged.conflicts.join(", ")
                ));
            }
            if merged.value == current_json {
                return None;
            }
            let mut text =
                serde_json::to_string_pretty(&merged.value).expect("JSON values serialize");
            text.push('\n');
            return Some(text.into_bytes());
        }
    }
    ui::warn(format_args!(
        "kept your changes to {shown}; delete it to get the template's version"
    ));
    None
}

/// Writes worktree files into the workspace's worktrees (`worktrees/<repo>/...`, not
/// other worktrees git knows about). Returns the paths written (or that would be),
/// relative to the workspace root. A clone or worktree that fails is skipped with a
/// warning.
pub fn refresh_all(workspace: &Workspace, renderer: &Renderer, mode: Mode) -> Result<Vec<String>> {
    let mut written = Vec::new();
    for repo in workspace.cloned_repos()? {
        let worktrees = match git::worktrees(&workspace.repo_dir(&repo)) {
            Ok(worktrees) => worktrees,
            Err(err) => {
                ui::warn(format_args!(
                    "skipped worktree files for repos/{repo}: {err:#}"
                ));
                continue;
            }
        };
        for worktree in worktrees {
            if !worktree.path.is_dir() || key(workspace, &repo, &worktree.path).is_none() {
                continue;
            }
            let target = Target {
                repo: &repo,
                branch: worktree.branch.as_deref().unwrap_or_default(),
                path: &worktree.path,
            };
            let relative = workspace.relative(&worktree.path);
            match install(workspace, renderer, &target, mode) {
                Ok(paths) => written.extend(paths.into_iter().map(|p| format!("{relative}/{p}"))),
                Err(err) => ui::warn(format_args!(
                    "skipped worktree files for {relative}: {err:#}"
                )),
            }
        }
    }
    Ok(written)
}

/// The worktree files missing from the workspace's worktrees, as (worktree, file) pairs
/// relative to the workspace root and the worktree. Files the repo tracks, and paths
/// through symlinks, don't count: `install` never writes those.
pub fn missing(workspace: &Workspace, renderer: &Renderer) -> Vec<(String, String)> {
    let mut missing = Vec::new();
    for repo in workspace.cloned_repos().unwrap_or_default() {
        let Ok(worktrees) = git::worktrees(&workspace.repo_dir(&repo)) else {
            continue;
        };
        for worktree in worktrees {
            if !worktree.path.is_dir() || key(workspace, &repo, &worktree.path).is_none() {
                continue;
            }
            let target = Target {
                repo: &repo,
                branch: worktree.branch.as_deref().unwrap_or_default(),
                path: &worktree.path,
            };
            let Ok(files) = renderer.render(workspace, &target).map(|r| r.files) else {
                continue;
            };
            for path in files.keys() {
                if workspace::reject_symlinks(&worktree.path, Path::new(path)).is_ok()
                    && !worktree.path.join(path).exists()
                    && !git::is_tracked(&worktree.path, path)
                {
                    missing.push((workspace.relative(&worktree.path), path.clone()));
                }
            }
        }
    }
    missing
}

/// Forgets what workbay wrote into a worktree, once it's removed. Takes the key from
/// [`key`], found before the worktree went away.
pub fn forget(workspace: &Workspace, repo: &str, key: &Path) {
    let relative = baseline_dir(repo).join(key);
    if workspace::reject_symlinks(&workspace.root, &relative).is_ok() {
        let _ = fs::remove_dir_all(workspace.root.join(relative));
    }
}

/// Where `path` sits under `worktrees/<repo>/`, or `None` for a worktree elsewhere (the
/// clone itself, or one made outside workbay). Identifies the worktree's baseline.
pub fn key(workspace: &Workspace, repo: &str, path: &Path) -> Option<PathBuf> {
    let parent = fs::canonicalize(workspace.worktrees_dir().join(repo)).ok()?;
    let path = fs::canonicalize(path).ok()?;
    let key = path.strip_prefix(&parent).ok()?;
    (!key.as_os_str().is_empty()).then(|| key.to_path_buf())
}

/// What workbay last wrote into each worktree, so an upgrade can tell which changes are
/// someone else's. Inside the clone's `.git`, which git ignores and worktrees share.
fn baseline_dir(repo: &str) -> PathBuf {
    Path::new("repos")
        .join(repo)
        .join(".git/workbay/worktree-files")
}

fn read_baseline(
    workspace: &Workspace,
    repo: &str,
    key: &Path,
    path: &str,
) -> Result<Option<Vec<u8>>> {
    let relative = baseline_dir(repo).join(key).join(path);
    workspace::reject_symlinks(&workspace.root, &relative)?;
    match fs::read(workspace.root.join(&relative)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("couldn't read {}", relative.display())),
    }
}

fn write_baseline(
    workspace: &Workspace,
    repo: &str,
    key: &Path,
    path: &str,
    contents: &[u8],
) -> Result<()> {
    let relative = baseline_dir(repo).join(key).join(path);
    workspace::reject_symlinks(&workspace.root, &relative)?;
    let file = workspace.root.join(&relative);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&file, contents).with_context(|| format!("couldn't write {}", relative.display()))
}

/// Adds `paths` to the main clone's `.git/info/exclude`, which every worktree of the
/// repo shares. Each is anchored to the worktree root. The file is read as bytes: it's
/// the user's, and needn't be UTF-8.
fn exclude(workspace: &Workspace, repo: &str, paths: &[&str]) -> Result<()> {
    let relative = Path::new("repos").join(repo).join(".git/info/exclude");
    workspace::reject_symlinks(&workspace.root, &relative)?;
    let file = workspace.root.join(&relative);
    let existing = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => {
            return Err(err).with_context(|| format!("couldn't read {}", relative.display()));
        }
    };
    let present: Vec<&[u8]> = existing
        .split(|&b| b == b'\n')
        .map(<[u8]>::trim_ascii_end)
        .collect();
    let missing: Vec<String> = paths
        .iter()
        .map(|path| format!("/{}", escape_pattern(path)))
        .filter(|line| !present.contains(&line.as_bytes()))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut text = existing.clone();
    if !text.is_empty() && !text.ends_with(b"\n") {
        text.push(b'\n');
    }
    if !present.contains(&EXCLUDE_HEADER.as_bytes()) {
        text.extend_from_slice(EXCLUDE_HEADER.as_bytes());
        text.push(b'\n');
    }
    for line in missing {
        text.extend_from_slice(line.as_bytes());
        text.push(b'\n');
    }
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&file, text).with_context(|| format!("couldn't write {}", relative.display()))
}

/// `path` as a gitignore pattern that matches only itself.
fn escape_pattern(path: &str) -> String {
    let mut out = String::new();
    for c in path.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\' | '!' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclude_patterns_match_only_the_path() {
        assert_eq!(
            escape_pattern(".claude/settings.local.json"),
            ".claude/settings.local.json"
        );
        assert_eq!(escape_pattern("a*b?[c]#!"), "a\\*b\\?\\[c\\]\\#\\!");
    }
}
