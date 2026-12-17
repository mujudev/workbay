//! The command-line interface: every command, argument, and its help text.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

const AFTER_HELP: &str = "\
Get started:
  wb init my-project              create a workspace in ./my-project
  wb repo add <url>               clone a repo into it
  wb worktree new <repo> <topic>  start a task in its own worktree (alias: wt)
  wb status                       see every clone, worktree, PR, and owning plan

Any other command runs `wb-<command>` from your PATH, so you can add your own.
Docs: https://github.com/mujudev/workbay";

const INIT_EXAMPLES: &str = "\
Examples:
  wb init billing-fix                    create ./billing-fix
  wb init                                turn the current directory into a workspace
  wb init demo --without claude          leave out the Claude Code layer
  wb init demo -t mine --var team=core   use your own template and set a variable";

const UPGRADE_EXAMPLES: &str = "\
Examples:
  wb upgrade --dry-run         see what would change
  wb upgrade                   apply it, then review with `git diff`
  wb upgrade --var team=core   change a template variable and render again";

const STATUS_EXAMPLES: &str = "\
Columns:
  CHANGES       uncommitted files, untracked ones included
  BEHIND/AHEAD  commits behind and ahead of the branch's upstream
  PR            the newest pull request for the branch (needs gh)
  PLAN          the plan whose `repos:` block names this worktree or branch

Examples:
  wb status
  wb status --offline
  wb status --json | jq '.[] | select(.changes > 0)'";

const SYNC_EXAMPLES: &str = "\
Examples:
  wb sync            every repo in workbay.toml
  wb sync api web    only these two";

const REPO_ADD_EXAMPLES: &str = "\
Examples:
  wb repo add git@github.com:acme/api.git --why \"the service we're changing\"
  wb repo add https://github.com/acme/web.git --name frontend";

const WORKTREE_NEW_EXAMPLES: &str = "\
Examples:
  wb worktree new api fix-login           a new branch <prefix>/fix-login
  wb worktree new api feature/search      an existing branch, checked out as is
  wb worktree new api --pr 123            pull request #123
  wb worktree new api spike --base v2.0   a new branch starting at v2.0";

const WORKTREE_RM_EXAMPLES: &str = "\
Examples:
  wb worktree rm api fix-login       by worktree directory
  wb worktree rm api you/fix-login   by branch";

const PLAN_NEW_EXAMPLES: &str = "\
Examples:
  wb plan new \"Fix rounding in invoices\"
  wb plan new \"Fix rounding\" --task https://tracker.example.com/ENG-42";

const BACKUP_EXAMPLES: &str = "\
Examples:
  wb backup                       push, or create the repo the first time
  wb backup --name acme-billing   create the GitHub repo under another name";

const CD_EXAMPLES: &str = "\
Examples:
  wb cd                 the workspace root
  wb cd api             repos/api
  wb cd api/fix-login   worktrees/api/fix-login
  wb cd notes/plans     any directory in the workspace";

const TEMPLATE_EXAMPLES: &str = "\
Examples:
  wb template ls
  wb template show default
  wb template new mine                   inherit from default, override what you need
  wb template eject default --as mine    copy all of default to change everything";

const SKILL_INSTALL_EXAMPLES: &str = "\
Examples:
  wb skill install                  for every agent, in your home directory
  wb skill install --target claude  only Claude Code (~/.claude/skills)
  wb skill install --project        in the current directory, to commit with a repo";

const HELP_EXAMPLES: &str = "\
Examples:
  wb help worktree new   the same as `wb worktree new --help`
  wb help --all          every command, for reading or handing to an agent";

const COMPLETIONS_EXAMPLES: &str = "\
Examples:
  source <(wb completions zsh)    in ~/.zshrc
  source <(wb completions bash)   in ~/.bashrc
  wb completions fish | source    in ~/.config/fish/config.fish";

const SHELL_INIT_EXAMPLES: &str = "\
Examples:
  eval \"$(wb shell-init zsh)\"     in ~/.zshrc
  eval \"$(wb shell-init bash)\"    in ~/.bashrc
  wb shell-init fish | source     in ~/.config/fish/config.fish";

/// Scaffold and manage multi-repo workspaces for you and your coding agents.
#[derive(Debug, Parser)]
#[command(
    name = "wb",
    version,
    max_term_width = 100,
    disable_help_subcommand = true,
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
    #[command(after_help = INIT_EXAMPLES)]
    Init(InitArgs),
    /// Bring the workspace up to date with its template, keeping your edits.
    ///
    /// Files the template owns (like CLAUDE.md) are overwritten, and .claude/settings.json
    /// is merged. Template changes to files the workspace owns (like AGENTS.md) aren't
    /// applied: they go to .workbay/upgrade.diff for you or an agent to fold in.
    #[command(after_help = UPGRADE_EXAMPLES)]
    Upgrade(UpgradeArgs),
    /// Show every clone and worktree: branch, changes, ahead/behind, PR, owning plan.
    #[command(after_help = STATUS_EXAMPLES)]
    Status(StatusArgs),
    /// Print a short offline snapshot of the workspace, for agent session-start hooks.
    ///
    /// It lists open plans, repos and worktrees, and anything that needs attention. It's
    /// fast, never touches the network, and always exits 0: problems are part of its
    /// output. The Claude Code layer runs it when a session starts.
    Brief,
    /// Clone missing repos, then fetch and fast-forward the rest.
    ///
    /// A main clone is fast-forwarded only when it's clean and on its default branch;
    /// otherwise it's fetched and left alone. Repos sync in parallel.
    #[command(after_help = SYNC_EXAMPLES)]
    Sync(SyncArgs),
    /// Add, list, or remove the repos the workspace uses.
    #[command(subcommand)]
    Repo(RepoCommand),
    /// Create, list, or remove worktrees (one per task).
    #[command(subcommand, visible_alias = "wt")]
    Worktree(WorktreeCommand),
    /// Create or list plans in notes/plans/.
    #[command(subcommand)]
    Plan(PlanCommand),
    /// Push the workspace to its remote, creating a private GitHub repo the first time.
    ///
    /// With no `origin` remote, it creates a GitHub repo with gh (private unless your
    /// config sets `backup.visibility`), adds it as `origin`, and pushes. After that it
    /// pushes to `origin`, wherever that is.
    #[command(after_help = BACKUP_EXAMPLES)]
    Backup(BackupArgs),
    /// Print a path in the workspace; with shell integration, change to it.
    #[command(after_help = CD_EXAMPLES)]
    Cd(CdArgs),
    /// Print the workspace root.
    Root,
    /// Show or edit your workbay config.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// List, inspect, or customize templates.
    #[command(subcommand, after_help = TEMPLATE_EXAMPLES)]
    Template(TemplateCommand),
    /// Check your setup and the current workspace for problems.
    ///
    /// Each check prints ok, warn, or FAIL with what to do about it. Exits non-zero only
    /// for failures, which are problems that stop workbay from working.
    Doctor,
    /// Print or install the Agent Skill that teaches coding agents to use wb.
    ///
    /// The skill is a SKILL.md file, in the open Agent Skills format, with the full command
    /// reference next to it. It's built into wb, so it always describes this version.
    #[command(subcommand)]
    Skill(SkillCommand),
    /// Print a shell completion script.
    #[command(after_help = COMPLETIONS_EXAMPLES)]
    Completions(CompletionsArgs),
    /// Print shell integration, so wb can change your shell's directory.
    ///
    /// A program can't change its parent shell's directory, so this prints a small `wb`
    /// shell function that wraps the binary and runs `cd` for it. `wb init`, `wb worktree new`,
    /// `wb cd`, and `wb worktree rm` (when you're inside the worktree) use it.
    #[command(after_help = SHELL_INIT_EXAMPLES)]
    ShellInit(ShellInitArgs),
    /// Print the help of wb or of a command, or of every command with --all.
    #[command(after_help = HELP_EXAMPLES)]
    Help(HelpArgs),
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

    /// Back the workspace up to a new GitHub repo (private by default) after creating it.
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
    #[command(after_help = REPO_ADD_EXAMPLES)]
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
pub enum WorktreeCommand {
    /// Create a worktree for a branch or pull request, and print its path.
    ///
    /// The worktree goes in worktrees/<repo>/, named after the branch without your prefix
    /// and with each / turned into -. Gitignored files that match `worktree.copy` in your
    /// config (.env files by default) are copied from the main clone, and the install
    /// command for the repo's lockfile is suggested or run.
    #[command(visible_alias = "add", after_help = WORKTREE_NEW_EXAMPLES)]
    New(WorktreeNewArgs),
    /// Remove a worktree; refuses if work would be lost.
    ///
    /// Refuses when the worktree has uncommitted changes or commits that aren't on any
    /// remote. Afterwards the local branch is deleted if git considers it merged, and kept
    /// otherwise.
    #[command(visible_alias = "rm", after_help = WORKTREE_RM_EXAMPLES)]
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
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Args)]
pub struct WorktreeNewArgs {
    /// Repo name (a directory under repos/).
    pub repo: String,

    /// Branch: an existing one is checked out as is; a new one gets your branch prefix.
    #[arg(required_unless_present = "pr")]
    pub branch: Option<String>,

    /// Check out this pull request instead (works for forks; needs gh).
    #[arg(long, value_name = "NUMBER", conflicts_with = "branch")]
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
    #[command(after_help = PLAN_NEW_EXAMPLES)]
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
        /// Print JSON (with each plan's frontmatter) instead of a table.
        #[arg(long)]
        json: bool,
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
    /// `<repo>` for a main clone, `<repo>/<worktree>` for a worktree, or any directory in
    /// the workspace; empty for the root.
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
        #[arg(long, value_name = "TEMPLATE", default_value = "default")]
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

#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// Print the skill's SKILL.md.
    Show,
    /// Install the skill where coding agents look for skills, and print the paths.
    ///
    /// Writes <dir>/workbay/SKILL.md and references/commands.md for each target, replacing
    /// an earlier install. Run it again after upgrading wb; `wb doctor` says when it's
    /// out of date.
    #[command(after_help = SKILL_INSTALL_EXAMPLES)]
    Install(SkillInstallArgs),
}

#[derive(Debug, Args)]
pub struct SkillInstallArgs {
    /// Install only for this target (repeatable; default: both).
    #[arg(long, value_name = "TARGET")]
    pub target: Vec<SkillTarget>,

    /// Install into the current directory's .claude/ and .agents/ instead of your home
    /// directory.
    #[arg(long)]
    pub project: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SkillTarget {
    /// .claude/skills, for Claude Code (or `$CLAUDE_CONFIG_DIR/skills`).
    Claude,
    /// .agents/skills, shared by Codex, Cursor, GitHub Copilot, Gemini CLI, and others.
    Agents,
}

#[derive(Debug, Args)]
pub struct HelpArgs {
    /// The command, such as `worktree new`.
    pub command: Vec<String>,

    /// Print the help of every command, as Markdown.
    #[arg(long, conflicts_with = "command")]
    pub all: bool,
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

    #[test]
    fn every_command_and_argument_has_help() {
        fn check(command: &clap::Command, path: &str, missing: &mut Vec<String>) {
            for sub in command.get_subcommands() {
                let sub_path = format!("{path} {}", sub.get_name());
                if sub.get_about().is_none() {
                    missing.push(sub_path.clone());
                }
                for arg in sub.get_arguments() {
                    let builtin = matches!(arg.get_id().as_str(), "help" | "version");
                    if !builtin && arg.get_help().is_none() {
                        missing.push(format!("{sub_path} <{}>", arg.get_id()));
                    }
                }
                check(sub, &sub_path, missing);
            }
        }
        let mut missing = Vec::new();
        check(&Cli::command(), "wb", &mut missing);
        assert!(missing.is_empty(), "no help text for: {missing:?}");
    }
}
