//! `.workbay/`: what workbay records about a workspace so `wb upgrade` can tell the
//! template's changes from yours. It holds `state.toml` (the template, layers,
//! variables, and document types the workspace was last rendered with) and `baseline/`
//! (that rendering).
//! Both are committed, so upgrades work from any clone of the workspace.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::doc_types::Types;
use crate::template::Rendered;
use crate::workspace;

pub const DIR_NAME: &str = ".workbay";
/// Where `wb upgrade` writes template changes it didn't apply.
pub const UPGRADE_DIFF: &str = "upgrade.diff";

const STATE_FILE: &str = "state.toml";
const BASELINE_DIR: &str = "baseline";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct State {
    /// The workbay version that last rendered the template.
    pub workbay_version: String,
    pub template: String,
    pub layers: Vec<String>,
    /// Template variables; upgrades reuse them so renders stay stable.
    #[serde(default)]
    pub vars: BTreeMap<String, toml::Value>,
    /// The template's document types, so commands don't need the template installed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub types: Types,
}

impl State {
    pub fn load(root: &Path) -> Result<Option<Self>> {
        workspace::reject_symlinks(root, &Path::new(DIR_NAME).join(STATE_FILE))?;
        let path = root.join(DIR_NAME).join(STATE_FILE);
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text)
                .map(Some)
                .with_context(|| format!("invalid workspace state {}", path.display())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err).with_context(|| format!("couldn't read {}", path.display())),
        }
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        workspace::reject_symlinks(root, &Path::new(DIR_NAME).join(STATE_FILE))?;
        let dir = root.join(DIR_NAME);
        fs::create_dir_all(&dir)?;
        let body = toml::to_string_pretty(self).context("couldn't serialize workspace state")?;
        let text = format!("# Written by workbay for `wb upgrade`. Don't edit by hand.\n\n{body}");
        let path = dir.join(STATE_FILE);
        fs::write(&path, text).with_context(|| format!("couldn't write {}", path.display()))
    }
}

pub fn upgrade_diff_path(root: &Path) -> PathBuf {
    root.join(DIR_NAME).join(UPGRADE_DIFF)
}

pub fn read_baseline(root: &Path) -> Result<Option<Rendered>> {
    workspace::reject_symlinks(root, &Path::new(DIR_NAME).join(BASELINE_DIR))?;
    let base = root.join(DIR_NAME).join(BASELINE_DIR);
    if !base.is_dir() {
        return Ok(None);
    }
    let mut files = BTreeMap::new();
    collect_files(&base, &base, &mut files)?;
    Ok(Some(Rendered { files }))
}

fn collect_files(base: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("couldn't read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            bail!(
                "{} is a symlink; the template baseline shouldn't have any, so workbay won't \
                 follow it. Restore .workbay/baseline/ from git, or delete it to upgrade without one",
                path.display()
            );
        }
        if file_type.is_dir() {
            collect_files(base, &path, files)?;
        } else {
            let relative = path
                .strip_prefix(base)
                .expect("walked paths are under the base");
            let key = relative.to_string_lossy().replace('\\', "/");
            files.insert(key, fs::read(&path)?);
        }
    }
    Ok(())
}

/// Replaces the baseline with `rendered`.
pub fn write_baseline(root: &Path, rendered: &Rendered) -> Result<()> {
    workspace::reject_symlinks(root, &Path::new(DIR_NAME).join(BASELINE_DIR))?;
    let base = root.join(DIR_NAME).join(BASELINE_DIR);
    if base.exists() {
        fs::remove_dir_all(&base).with_context(|| format!("couldn't clear {}", base.display()))?;
    }
    for (path, contents) in &rendered.files {
        let target = base.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, contents)
            .with_context(|| format!("couldn't write {}", target.display()))?;
    }
    Ok(())
}
