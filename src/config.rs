//! Your workbay config. It lives at `$XDG_CONFIG_HOME/workbay/config.toml`
//! (`~/.config/workbay/config.toml` by default), or wherever `WORKBAY_CONFIG` points.
//! The file is optional: every setting has a default.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::{github, ui};

/// Install commands tried when a worktree has no match in your config, first match wins.
const BUILTIN_INSTALL_RULES: &[(&str, &str)] = &[
    ("pnpm-lock.yaml", "pnpm install"),
    ("bun.lockb", "bun install"),
    ("bun.lock", "bun install"),
    ("yarn.lock", "yarn install"),
    ("package-lock.json", "npm install"),
    ("uv.lock", "uv sync"),
    ("poetry.lock", "poetry install"),
    ("Pipfile.lock", "pipenv install"),
    ("Cargo.lock", "cargo fetch"),
    ("go.sum", "go mod download"),
    ("Gemfile.lock", "bundle install"),
    ("mix.lock", "mix deps.get"),
    ("composer.lock", "composer install"),
];

/// A starter config with every setting commented out at its default.
pub const STARTER: &str = r#"# workbay config. Every setting is optional; the values shown are the defaults.
# Docs: https://github.com/mujudev/workbay/blob/main/docs/configuration.md

# Template for `wb init` when --template isn't given. `wb template ls` lists them.
# template = "default"

# Template layers for new workspaces. Unset means the template's own defaults.
# layers = ["claude"]

# Prefix for new branches made by `wb worktree new`: <prefix>/<topic>. Unset means your
# GitHub login (from gh); "" means no prefix.
# branch_prefix = "your-name"

# Extra variables for your own templates, available as {{ key }}.
# [vars]
# team = "platform"

[worktree]
# Gitignored files to copy from the main clone into each new worktree (glob on file
# names), and how deep to look for them.
# copy = [".env", ".env.*"]
# copy_depth = 3

# After creating a worktree: "suggest" prints the install command, "always" runs it,
# "never" stays quiet. `wb worktree new --install` / `--no-install` override this.
# install = "suggest"

# Install commands by lockfile, checked before the built-in list (pnpm, bun, yarn, npm,
# uv, poetry, pipenv, cargo, go, bundler, mix, composer).
# install_commands = [
#   { lockfile = "deno.lock", run = "deno install" },
# ]

[hooks]
# Shell commands run after `wb init` (in the new workspace), `wb repo new` (in the new
# repo), `wb worktree new` (in the new worktree), `wb plan done`, and `wb clean` (both in
# the workspace root). They all get WORKBAY_ROOT and WORKBAY_NAME; repo hooks also get
# WORKBAY_REPO; worktree hooks WORKBAY_REPO, WORKBAY_BRANCH, and WORKBAY_WORKTREE; plan
# hooks WORKBAY_PLAN and WORKBAY_PLAN_STATUS; clean hooks WORKBAY_REMOVED (the removed
# worktrees, one per line).
# post_init = []
# post_repo_new = []           # e.g. your own scaffolder for a new service
# post_worktree = ["direnv allow"]
# post_plan_done = []
# post_clean = []

[plans]
# An active plan with no log entry, plan edit, or commit in its worktrees for this many
# days shows as idle in `wb status --by-plan` and `wb brief`. 0 turns that off.
# idle_days = 7

[backup]
# Where `wb backup` creates the workspace's GitHub repo. Unset owner means your login.
# owner = "your-name"
# visibility = "private"   # private | internal | public
"#;

/// The effective configuration: your file merged over the defaults.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub template: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_prefix: Option<String>,
    pub vars: BTreeMap<String, toml::Value>,
    pub worktree: WorktreeConfig,
    pub hooks: HooksConfig,
    pub plans: PlansConfig,
    pub backup: BackupConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            template: "default".to_owned(),
            layers: None,
            branch_prefix: None,
            vars: BTreeMap::new(),
            worktree: WorktreeConfig::default(),
            hooks: HooksConfig::default(),
            plans: PlansConfig::default(),
            backup: BackupConfig::default(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorktreeConfig {
    pub copy: Vec<String>,
    pub copy_depth: usize,
    pub install: InstallMode,
    pub install_commands: Vec<InstallRule>,
}

impl Default for WorktreeConfig {
    fn default() -> Self {
        Self {
            copy: vec![".env".to_owned(), ".env.*".to_owned()],
            copy_depth: 3,
            install: InstallMode::Suggest,
            install_commands: Vec::new(),
        }
    }
}

/// What `wb worktree new` does about installing dependencies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallMode {
    #[default]
    Suggest,
    Always,
    Never,
}

/// "If this lockfile exists, run this command."
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallRule {
    pub lockfile: String,
    pub run: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_field_names,
    reason = "the field names are the config keys"
)]
pub struct HooksConfig {
    pub post_init: Vec<String>,
    pub post_repo_new: Vec<String>,
    pub post_worktree: Vec<String>,
    pub post_plan_done: Vec<String>,
    pub post_clean: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlansConfig {
    pub idle_days: u32,
}

impl Default for PlansConfig {
    fn default() -> Self {
        Self { idle_days: 7 }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackupConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub visibility: Visibility,
}

/// GitHub repository visibility for `wb backup`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    #[default]
    Private,
    Internal,
    Public,
}

impl Visibility {
    /// The `gh repo create` flag value.
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Private => "private",
            Visibility::Internal => "internal",
            Visibility::Public => "public",
        }
    }
}

impl Config {
    /// Loads the config file, or the defaults if there isn't one.
    pub fn load() -> Result<Self> {
        let path = path()?;
        match fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text)
                .with_context(|| format!("invalid config file {}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).with_context(|| format!("couldn't read {}", path.display())),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Ok(toml::from_str(text)?)
    }

    /// The command that installs dependencies in `dir`, judged by its lockfiles.
    pub fn install_command(&self, dir: &Path) -> Option<String> {
        let custom = self
            .worktree
            .install_commands
            .iter()
            .map(|r| (r.lockfile.as_str(), r.run.as_str()));
        let builtin = BUILTIN_INSTALL_RULES.iter().copied();
        for (lockfile, run) in custom.chain(builtin) {
            if dir.join(lockfile).is_file() {
                return Some(run.to_owned());
            }
        }
        None
    }

    /// The prefix for new branches: `WORKBAY_BRANCH_PREFIX`, then `branch_prefix` in the
    /// config, then your GitHub login. Empty if none of those is available.
    pub fn resolve_branch_prefix(&self) -> Result<String> {
        let prefix = self.branch_prefix_for(None)?;
        if prefix.source == PrefixSource::None {
            warn_no_prefix();
        }
        Ok(prefix.value)
    }

    /// The prefix for new branches, and where it comes from. The prefix is personal:
    /// `WORKBAY_BRANCH_PREFIX`, then your config, then your GitHub login. `recorded`, the
    /// prefix of whoever created the workspace, is never used for new branches: with none
    /// of your own, `PrefixSource::Workspace` says the workspace expects one.
    pub fn branch_prefix_for(&self, recorded: Option<&str>) -> Result<BranchPrefix> {
        let (value, source) = if let Ok(value) = env::var("WORKBAY_BRANCH_PREFIX") {
            (value, PrefixSource::Env)
        } else if let Some(value) = &self.branch_prefix {
            (value.clone(), PrefixSource::Config)
        } else if let Some(login) = github_login() {
            (login, PrefixSource::GitHub)
        } else if let Some(value) = recorded.filter(|value| !value.is_empty()) {
            (value.to_owned(), PrefixSource::Workspace)
        } else {
            (String::new(), PrefixSource::None)
        };
        validate_branch_prefix(&value)?;
        Ok(BranchPrefix { value, source })
    }
}

/// Where the branch prefix came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixSource {
    Env,
    Config,
    GitHub,
    /// You have none, and the workspace recorded one when it was created (someone
    /// else's, maybe): `wb worktree new` refuses new branches until you set yours.
    Workspace,
    None,
}

pub struct BranchPrefix {
    pub value: String,
    pub source: PrefixSource,
}

impl BranchPrefix {
    /// "'alice' (from config)", for `wb doctor`.
    pub fn describe(&self) -> String {
        let value = &self.value;
        match self.source {
            PrefixSource::Env => format!("branch prefix '{value}' (from WORKBAY_BRANCH_PREFIX)"),
            PrefixSource::Config => format!("branch prefix '{value}' (from config)"),
            PrefixSource::GitHub => format!("branch prefix '{value}' (your GitHub login)"),
            PrefixSource::Workspace => format!(
                "no branch prefix of your own, and this workspace's branches are prefixed \
                 ('{value}/' was recorded when it was created): `wb worktree new` won't create a \
                 branch until you set yours with `wb config set branch_prefix <you>`"
            ),
            PrefixSource::None => {
                "no branch prefix: set one with `wb config set branch_prefix <you>`, or log in to gh"
                    .to_owned()
            }
        }
    }
}

/// Your GitHub login: from gh, or when gh can't answer (offline, or a sandbox without its
/// credentials), the one it last reported. Without the remembered one, a workspace's own
/// creator would look like a stranger to it whenever gh is unreachable.
fn github_login() -> Option<String> {
    // Only in an absolute directory: a relative WORKBAY_CONFIG would put the file in the
    // current directory, maybe someone else's workspace, whose copy would then be trusted.
    let remembered = dir()
        .ok()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(GITHUB_LOGIN_FILE));
    match github::login() {
        Ok(login) => {
            if let Some(path) = remembered
                && fs::read_to_string(&path).ok().as_deref().map(str::trim) != Some(login.as_str())
            {
                // Best effort: without it, only an offline run loses the prefix.
                let _ = path
                    .parent()
                    .map(fs::create_dir_all)
                    .transpose()
                    .and_then(|_| fs::write(&path, format!("{login}\n")));
            }
            Some(login)
        }
        Err(_) => remembered
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|login| login.trim().to_owned())
            .filter(|login| !login.is_empty()),
    }
}

/// In the config directory: the GitHub login gh last reported.
const GITHUB_LOGIN_FILE: &str = "github-login";

pub fn warn_no_prefix() {
    ui::warn(
        "couldn't get your GitHub login from gh, so new branches get no prefix; \
         set one with `wb config set branch_prefix <you>`",
    );
}

/// Checks that a branch prefix is safe to use in git refs and file paths.
pub fn validate_branch_prefix(prefix: &str) -> Result<()> {
    let valid = prefix
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
        && !prefix.starts_with(['/', '.', '-'])
        && !prefix.ends_with(['/', '.'])
        && !prefix.contains("..")
        && !prefix.contains("//");
    if !valid {
        bail!(
            "branch prefix '{prefix}' isn't usable in branch names; use letters, digits, \
             '-', '_', '.', or '/'"
        );
    }
    Ok(())
}

/// The path of the config file (it may not exist).
pub fn path() -> Result<PathBuf> {
    if let Some(path) = env::var_os("WORKBAY_CONFIG") {
        return Ok(PathBuf::from(path));
    }
    Ok(dir()?.join("config.toml"))
}

/// The workbay config directory, which also holds your templates.
pub fn dir() -> Result<PathBuf> {
    if let Some(path) = env::var_os("WORKBAY_CONFIG") {
        let path = PathBuf::from(path);
        return Ok(path.parent().map(Path::to_path_buf).unwrap_or_default());
    }
    if let Some(base) = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        && base.is_absolute()
    {
        return Ok(base.join("workbay"));
    }
    let home = env::var_os("HOME").context("can't find your home directory: HOME isn't set")?;
    Ok(PathBuf::from(home).join(".config").join("workbay"))
}

pub fn templates_dir() -> Result<PathBuf> {
    Ok(dir()?.join("templates"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_config_parses_to_the_defaults() {
        let parsed = Config::parse(STARTER).unwrap();
        let defaults = Config::default();
        assert_eq!(
            toml::to_string(&parsed).unwrap(),
            toml::to_string(&defaults).unwrap()
        );
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let err = Config::parse("not_a_setting = \"x\"\n").unwrap_err();
        assert!(format!("{err:#}").contains("not_a_setting"), "{err:#}");
    }

    #[test]
    fn parses_custom_settings() {
        let config = Config::parse(
            r#"
            branch_prefix = "me"
            [worktree]
            install = "always"
            install_commands = [{ lockfile = "deno.lock", run = "deno install" }]
            [backup]
            visibility = "public"
            "#,
        )
        .unwrap();
        assert_eq!(config.branch_prefix.as_deref(), Some("me"));
        assert_eq!(config.worktree.install, InstallMode::Always);
        assert_eq!(config.worktree.install_commands[0].run, "deno install");
        assert_eq!(config.backup.visibility, Visibility::Public);
        assert_eq!(config.worktree.copy, vec![".env", ".env.*"]);
    }

    #[test]
    fn custom_install_rules_win_over_builtin_ones() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("package-lock.json"), "{}").unwrap();
        let mut config = Config::default();
        assert_eq!(
            config.install_command(dir.path()).as_deref(),
            Some("npm install")
        );
        config.worktree.install_commands.push(InstallRule {
            lockfile: "package-lock.json".to_owned(),
            run: "npm ci".to_owned(),
        });
        assert_eq!(
            config.install_command(dir.path()).as_deref(),
            Some("npm ci")
        );
    }

    #[test]
    fn branch_prefix_validation() {
        for good in ["", "me", "first.last", "team/me", "a_b-c"] {
            assert!(validate_branch_prefix(good).is_ok(), "{good}");
        }
        for bad in ["/me", "me/", "a..b", "a b", "-x", "a//b", "me."] {
            assert!(validate_branch_prefix(bad).is_err(), "{bad}");
        }
    }
}
