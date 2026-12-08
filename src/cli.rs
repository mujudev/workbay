//! The command-line interface: every command, argument, and its help text.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

const AFTER_HELP: &str = "\
Get started:
  wb init my-project      create a workspace in ./my-project
  wb repo add <url>       clone a repo into it
  wb wt new <repo> <topic>  start a task in its own worktree
  wb status               see every clone, worktree, PR, and owning plan

Any other command runs `wb-<command>` from your PATH, so you can add your own.";

/// Scaffold and manage multi-repo workspaces for you and your coding agents.
#[derive(Debug, Parser)]
#[command(
    name = "wb",
    version,
    propagate_version = true,
    max_term_width = 100,
    after_help = AFTER_HELP
)]
pub struct Cli {
    /// Run as if wb was started in DIR.
    #[arg(short = 'C', global = true, value_name = "DIR")]
    pub directory: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a workspace from a template (in ./NAME, or the current directory).
    Init(InitArgs),
    /// Bring the workspace up to date with its template, keeping your edits.
    Upgrade(UpgradeArgs),
    /// Show every clone and worktree: branch, changes, ahead/behind, PR, owning plan.
    Status(StatusArgs),
    /// Print a short offline snapshot of the workspace, for agent session-start hooks.
    Brief,
    /// Clone missing repos, then fetch and fast-forward the rest.
    Sync(SyncArgs),
    /// Add, list, or remove the repos the workspace uses.
    #[command(subcommand)]
    Repo(RepoCommand),
    /// Create, list, or remove worktrees (one per task).
    #[command(subcommand, visible_alias = "worktree")]
    Wt(WtCommand),
    /// Create or list plans in notes/plans/.
    #[command(subcommand)]
    Plan(PlanCommand),
    /// Push the workspace to its remote, creating a private GitHub repo the first time.
    Backup(BackupArgs),
    /// Print a path in the workspace; with shell integration, change to it.
    Cd(CdArgs),
    /// Print the workspace root.
    Root,
    /// Show or edit your workbay config.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// List, inspect, or customize templates.
    #[command(subcommand)]
    Template(TemplateCommand),
    /// Check your setup and the current workspace for problems.
    Doctor,
    /// Print a shell completion script.
    Completions(CompletionsArgs),
    /// Print shell integration that lets `wb init`, `wb wt new`, and `wb cd` change directory.
    ShellInit(ShellInitArgs),
    #[command(external_subcommand)]
    External(Vec<OsString>),
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// Workspace name. Creates ./NAME; without it, the current directory becomes the
    /// workspace.
    pub name: Option<String>,

    /// Template to use (default: `template` in your config, else "default").
    #[arg(short, long)]
    pub template: Option<String>,

    /// Enable a template layer on top of the defaults (repeatable).
    #[arg(long = "with", value_name = "LAYER")]
    pub with: Vec<String>,

    /// Disable a default template layer (repeatable).
    #[arg(long = "without", value_name = "LAYER")]
    pub without: Vec<String>,

    /// Set a template variable (repeatable).
    #[arg(long = "var", value_name = "KEY=VALUE")]
    pub vars: Vec<String>,

    /// Skip `git init` and the first commit.
    #[arg(long)]
    pub no_git: bool,

    /// Back the workspace up to a new private GitHub repo after creating it.
    #[arg(long, conflicts_with = "no_git")]
    pub backup: bool,
}

#[derive(Debug, Args)]
pub struct UpgradeArgs {
    /// Show what would change without writing anything.
    #[arg(long)]
    pub dry_run: bool,

    /// Change a template variable recorded for this workspace (repeatable).
    #[arg(long = "var", value_name = "KEY=VALUE")]
    pub vars: Vec<String>,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    /// Skip pull request lookups (no network).
    #[arg(long, alias = "no-pr")]
    pub offline: bool,

    /// Print JSON instead of a table.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct SyncArgs {
    /// Only these repos (default: every repo in workbay.toml).
    pub repos: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum RepoCommand {
    /// Clone a repo into repos/ and add it to workbay.toml.
    Add {
        /// Clone URL (https, ssh, or a local path).
        url: String,
        /// Directory name under repos/ (default: from the URL).
        #[arg(long)]
        name: Option<String>,
        /// Why the workspace needs this repo; recorded in workbay.toml.
        #[arg(long)]
        why: Option<String>,
    },
    /// List the repos in workbay.toml.
    #[command(visible_alias = "ls")]
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Remove a repo from workbay.toml and delete its clone.
    #[command(visible_alias = "rm")]
    Remove {
        /// Repo name.
        name: String,
        /// Delete the clone even if it has uncommitted or unpushed work.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum WtCommand {
    /// Create a worktree for a branch or pull request, and print its path.
    #[command(visible_alias = "add")]
    New(WtNewArgs),
    /// Remove a worktree; refuses if work would be lost.
    #[command(visible_alias = "rm")]
    Remove {
        /// Repo name.
        repo: String,
        /// Worktree directory name, or the branch checked out in it.
        worktree: String,
        /// Remove even with uncommitted changes or unpushed commits.
        #[arg(long)]
        force: bool,
    },
    /// List worktrees (all repos, or one).
    #[command(visible_alias = "ls")]
    List {
        /// Only this repo.
        repo: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct WtNewArgs {
    /// Repo name (a directory under repos/).
    pub repo: String,

    /// Branch: an existing one is checked out as is; a new one gets your branch prefix.
    #[arg(required_unless_present = "pr")]
    pub branch: Option<String>,

    /// Check out this pull request instead (works for forks; needs gh).
    #[arg(long, conflicts_with = "branch")]
    pub pr: Option<u32>,

    /// Start a new branch from this ref instead of the default branch.
    #[arg(long, value_name = "REF", conflicts_with = "pr")]
    pub base: Option<String>,

    /// Run the dependency install command in the new worktree.
    #[arg(long, conflicts_with = "no_install")]
    pub install: bool,

    /// Don't run or suggest the install command.
    #[arg(long)]
    pub no_install: bool,
}

#[derive(Debug, Subcommand)]
pub enum PlanCommand {
    /// Create notes/plans/YYYY-MM-DD-<title>.md from the plan template, and print its path.
    New {
        /// Plan title.
        title: String,
        /// Link to the task in your tracker.
        #[arg(long, value_name = "URL")]
        task: Option<String>,
    },
    /// List plans (open ones unless --all).
    #[command(visible_alias = "ls")]
    List {
        /// Include done and abandoned plans.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Debug, Args)]
pub struct BackupArgs {
    /// GitHub repo name to create (default: the workspace name).
    #[arg(long)]
    pub name: Option<String>,
}

#[derive(Debug, Args)]
pub struct CdArgs {
    /// `<repo>` for a main clone, `<repo>/<worktree>` for a worktree; empty for the root.
    pub target: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the config file's path.
    Path,
    /// Print the effective config (your file plus defaults).
    Show,
    /// Open the config file in $VISUAL or $EDITOR, creating it first if needed.
    Edit,
    /// Write a commented starter config file.
    Init {
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum TemplateCommand {
    /// List available templates.
    #[command(visible_alias = "ls")]
    List,
    /// Show a template's layers, upgrade rules, and files.
    Show {
        /// Template name.
        #[arg(default_value = "default")]
        name: String,
    },
    /// Create a template that inherits from another, to override only what you need.
    New {
        /// Name for the new template.
        name: String,
        /// Template to inherit from.
        #[arg(long, default_value = "default")]
        from: String,
    },
    /// Copy a template's files into your config directory to customize all of it.
    Eject {
        /// Template to copy.
        #[arg(default_value = "default")]
        name: String,
        /// Name for the copy (default: the same name, which then replaces the built-in).
        #[arg(long = "as", value_name = "NAME")]
        as_name: Option<String>,
        /// Overwrite an existing template with that name.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Args)]
pub struct CompletionsArgs {
    /// Shell to generate completions for.
    pub shell: clap_complete::Shell,
}

#[derive(Debug, Args)]
pub struct ShellInitArgs {
    /// Shell to integrate with.
    pub shell: ShellKind,
}

/// Shells that `wb shell-init` supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ShellKind {
    Bash,
    Zsh,
    Fish,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
