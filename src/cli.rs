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

Join a teammate's workspace: `git clone <url>`, then `wb sync` and `wb brief` in it.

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
  wb upgrade --var team=core   change a template variable and render again
  wb upgrade --split-decisions move notes/decisions.md entries into notes/decisions/";

const STATUS_EXAMPLES: &str = "\
Columns:
  CHANGES       uncommitted files, untracked ones included
  BEHIND/AHEAD  commits behind and ahead of the branch's upstream; with no upstream,
                how many are on no remote (unpushed)
  PR            the newest pull request for the branch (needs gh)
  PLAN          the plan whose `repos:` block names this worktree or branch

Examples:
  wb status
  wb status --offline
  wb status --json | jq '.worktrees[] | select(.changes > 0)'
  wb status --by-plan   what each plan needs: waiting on you, ready for review, ...";

const SYNC_EXAMPLES: &str = "\
Examples:
  wb sync            every repo in workbay.toml
  wb sync api web    only these two";

const REPO_ADD_EXAMPLES: &str = "\
Examples:
  wb repo add git@github.com:acme/api.git --why \"the service we're changing\"
  wb repo add https://github.com/acme/web.git --name frontend";

const REPO_NEW_EXAMPLES: &str = "\
Examples:
  wb repo new payments --why \"the service we're building\"
  wb worktree new payments first-endpoint   then work in it as in any repo";

const WORKTREE_NEW_EXAMPLES: &str = "\
Examples:
  wb worktree new api fix-login           a new branch <prefix>/fix-login
  wb worktree new api feature/search      an existing branch, checked out as is
  wb worktree new api,web fix-login       the same new branch in two repos
  wb worktree new api --pr 123            pull request #123
  wb worktree new api spike --base v2.0   a new branch starting at v2.0
  wb worktree new api fix-login --plan fix-login
                                          and record it in that plan's `repos:`
  wb worktree new --plan fix-login        recreate that plan's worktrees on this machine";

const WORKTREE_RM_EXAMPLES: &str = "\
Examples:
  wb worktree rm api fix-login       by worktree directory
  wb worktree rm api you/fix-login   by branch";

const NEW_EXAMPLES: &str = "\
Examples:
  wb new --list                         the workspace's document types
  wb new plan \"Fix rounding in invoices\"  the same as `wb plan new`
  wb new plan \"Fix rounding\" --task https://tracker.example.com/ENG-42";

const PLAN_NEW_EXAMPLES: &str = "\
Examples:
  wb plan new \"Fix rounding in invoices\"
  wb plan new \"Fix rounding\" --task https://tracker.example.com/ENG-42";

const PLAN_NOTE_EXAMPLES: &str = "\
Examples:
  wb plan note fix-login \"Parser handles empty input; next: wire it into the API\"
  wb plan note fix-login \"Blocked on the schema review\" --author claude
  wb plan note \"Tests pass; next: docs\"     inside a worktree: its plan

The author comes from --author, then WORKBAY_AUTHOR, then git's user.name.";

const PLAN_SHOW_EXAMPLES: &str = "\
Examples:
  wb plan show fix-login            status, worktrees, open steps, latest log entries
  wb plan show fix-login --json     everything, for scripts and agents";

const PLAN_SET_EXAMPLES: &str = "\
Examples:
  wb plan set fix-login status=active owner=claude
  wb plan set fix-login waiting_on=review pr=https://github.com/acme/api/pull/42
  wb plan set fix-login waiting_on=          clear it
  wb plan set waiting_on=ci                  inside a worktree: its plan";

const PLAN_STEP_EXAMPLES: &str = "\
Examples:
  wb plan step fix-login 2            the second step
  wb plan step fix-login \"parser\"     the step whose text contains \"parser\"
  wb plan step fix-login 2 4          the second and fourth
  wb plan step fix-login 2 --undo     uncheck it
  wb plan step 3                      inside a worktree: its plan";

const PLAN_DONE_EXAMPLES: &str = "\
Examples:
  wb plan done fix-login
  wb plan done fix-login --note \"Shipped in #42\"
  wb plan done spike --abandoned --note \"Approach didn't scale\"";

const CLEAN_EXAMPLES: &str = "\
Examples:
  wb clean --dry-run   see what would be removed, and why
  wb clean             remove them
  wb clean --offline   don't ask GitHub which pull requests are merged";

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

const DOCTOR_EXAMPLES: &str = "\
Examples:
  wb doctor            check everything; fails only when workbay can't work
  wb doctor --strict   also fail on gaps in strict document types, for CI or a pre-commit hook";

const CONFIG_SET_EXAMPLES: &str = "\
Examples:
  wb config set branch_prefix alice   new branches are alice/<topic>
  wb config set template acme         new workspaces use your template acme";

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
    /// is merged. Template changes to files the workspace owns (like AGENTS.md) are applied
    /// only when the workspace never edited the file; otherwise they go to
    /// .workbay/upgrade.diff for you or an agent to fold in. The
    /// template's worktree files are updated in every worktree under worktrees/, keeping
    /// changes made there.
    #[command(after_help = UPGRADE_EXAMPLES)]
    Upgrade(UpgradeArgs),
    /// Show every clone and worktree: branch, changes, ahead/behind, PR, owning plan.
    #[command(after_help = STATUS_EXAMPLES)]
    Status(StatusArgs),
    /// Print a short offline snapshot of the workspace, for agent session-start hooks.
    ///
    /// It lists open plans, repos and worktrees, and anything that needs attention. Inside
    /// a worktree, it shows the plan that owns it instead: status, open steps, and latest
    /// progress log entries. It's fast, never touches the network, and always exits 0:
    /// problems are part of its output. The Claude Code layer runs it when a session
    /// starts.
    Brief,
    /// Clone missing repos, then fetch and fast-forward the rest.
    ///
    /// A main clone is fast-forwarded only when it's clean and on its default branch;
    /// otherwise it's fetched and left alone. Repos sync in parallel. With no repos named,
    /// the workspace repo comes first: it's fast-forwarded from its remote when that's safe,
    /// so teammates' plans, notes, and new repos arrive; otherwise it says what to run.
    #[command(after_help = SYNC_EXAMPLES)]
    Sync(SyncArgs),
    /// Add, list, or remove the repos the workspace uses.
    #[command(subcommand)]
    Repo(RepoCommand),
    /// Create, list, or remove worktrees (one per task).
    #[command(subcommand, visible_alias = "wt")]
    Worktree(WorktreeCommand),
    /// Create a document from its type's scaffold (a plan, ...), and print its path.
    ///
    /// The workspace's template defines the document types: where each type's documents
    /// live, how they're named, and the scaffold, <dir>/TEMPLATE.md, that a new one starts
    /// from. The title goes in its first heading (and `title:`, if the scaffold has one),
    /// and today's date replaces each YYYY-MM-DD.
    #[command(after_help = NEW_EXAMPLES)]
    New(NewArgs),
    /// Create, list, show, and update plans in notes/plans/.
    #[command(subcommand)]
    Plan(PlanCommand),
    /// Remove worktrees whose work is finished: branch merged, or plan done.
    ///
    /// A worktree is finished when the plan that records it is done or abandoned, its
    /// merged pull request holds all its commits (asked of GitHub through gh, unless
    /// --offline), or its pushed branch is already in the default branch. Removal refuses,
    /// as `wb worktree rm` does, when work would be lost; commits in a merged pull request
    /// count as safe even after a squash merge.
    #[command(after_help = CLEAN_EXAMPLES)]
    Clean(CleanArgs),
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
    /// for failures, which are problems that stop workbay from working. In a workspace it
    /// also checks the content: documents missing frontmatter or required fields, broken
    /// relative links, an oversized AGENTS.md, and files git can see that look like
    /// secrets, symlinks, or large binaries outside assets/. Those are warnings.
    #[command(after_help = DOCTOR_EXAMPLES)]
    Doctor(DoctorArgs),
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

    /// Also move each entry of notes/decisions.md into its own decision file (in
    /// notes/decisions/ by default), leaving the log as a list of where each went.
    #[arg(long)]
    pub split_decisions: bool,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    /// Skip pull request lookups (no network).
    #[arg(long, alias = "no-pr")]
    pub offline: bool,

    /// Group by plan, with what each needs: waiting on you, ready for review, blocked,
    /// idle, active, or draft. Worktrees no plan claims come last.
    #[arg(long)]
    pub by_plan: bool,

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
    ///
    /// For a repo already in the workspace, it updates the reason (`--why`) instead. For
    /// one started with `wb repo new`, it connects it: it records the URL and sets
    /// `origin`, and you push.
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
    /// Start a repo that doesn't exist anywhere yet, in repos/, and add it to workbay.toml.
    ///
    /// It gets an empty first commit, so worktrees can branch from it right away, and no
    /// remote: create the repo wherever you host code, then `wb repo add <url> --name
    /// <name>` connects it. Until then its commits exist only on this machine.
    #[command(after_help = REPO_NEW_EXAMPLES)]
    New {
        /// Directory name under repos/.
        name: String,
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
    /// config (.env files by default) are copied from the main clone, the template's
    /// worktree files (like CLAUDE.local.md, which points agents back to the workspace) are
    /// written and hidden from git, and the install command for the repo's lockfile is
    /// suggested or run.
    #[command(visible_alias = "add", after_help = WORKTREE_NEW_EXAMPLES)]
    New(WorktreeNewArgs),
    /// Remove a worktree; refuses if work would be lost.
    ///
    /// Refuses when the worktree has uncommitted changes or commits that aren't on any
    /// remote. Afterwards the local branch is deleted when the default branch has all its
    /// commits, or when they're all on its upstream (the branch stays on the remote), and
    /// kept otherwise. The note says which.
    #[command(visible_alias = "rm", after_help = WORKTREE_RM_EXAMPLES)]
    Remove {
        /// Repo name, or several, comma-separated (api,web).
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
    /// Repo name (a directory under repos/), or several, comma-separated (api,web), for
    /// the same branch in each. Leave it out, with --plan, to recreate the plan's recorded
    /// worktrees (on a fresh clone of the workspace, say).
    #[arg(required_unless_present = "plan", value_name = "REPO")]
    pub repo: Option<String>,

    /// The topic of a new branch, which gets your prefix (<prefix>/<topic>), or an existing
    /// branch, checked out as is.
    #[arg(value_name = "TOPIC")]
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

    /// Record the worktree in this plan's `repos:` block (a file name, the slug after the
    /// date, or a unique part of either), and mark a draft plan active. Without a repo,
    /// recreate the worktrees the plan records that aren't here.
    #[arg(long, value_name = "PLAN")]
    pub plan: Option<String>,
}

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Fail on gaps (missing frontmatter or required fields) in documents of a type the
    /// template marks strict.
    #[arg(long)]
    pub strict: bool,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// The document type (see --list).
    #[arg(value_name = "TYPE", required_unless_present = "list")]
    pub doc_type: Option<String>,
    /// The document's title.
    #[arg(required_unless_present = "list")]
    pub title: Option<String>,
    /// Link to the task in your tracker, in the `task:` field.
    #[arg(long, value_name = "URL")]
    pub task: Option<String>,
    /// List the workspace's document types instead.
    #[arg(long, conflicts_with_all = ["doc_type", "title", "task"])]
    pub list: bool,
    /// With --list, print JSON.
    #[arg(long, requires = "list")]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum PlanCommand {
    /// Create notes/plans/YYYY-MM-DD-<title>.md from the plan template, and print its path.
    ///
    /// The same as `wb new plan`.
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
    /// Show a plan: status, worktrees, open steps, and the latest progress log entries.
    #[command(after_help = PLAN_SHOW_EXAMPLES)]
    Show {
        /// The plan: a file name, the slug after the date, or a unique part of either.
        /// Inside a worktree a plan claims, that plan.
        plan: Option<String>,
        /// How many log entries to show.
        #[arg(long, value_name = "N", default_value_t = 5)]
        log: usize,
        /// Print JSON (frontmatter, open steps, and the whole log) instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Append an entry to a plan's progress log, and set its `updated` date.
    #[command(
        after_help = PLAN_NOTE_EXAMPLES,
        override_usage = "wb plan note [PLAN] <MESSAGE> [--author <AUTHOR>]"
    )]
    Note {
        /// The plan (a file name, the slug after the date, or a unique part of either;
        /// optional inside its worktree), then the entry: what happened, and what's next.
        #[arg(value_name = "PLAN | MESSAGE", required = true, num_args = 1..=2)]
        args: Vec<String>,
        /// Who's writing: a person, or the agent's name.
        #[arg(long, env = "WORKBAY_AUTHOR", hide_env = true)]
        author: Option<String>,
    },
    /// Set fields in a plan's frontmatter, and its `updated` date.
    ///
    /// Keys: `status` (draft, active, or blocked; `wb plan done` finishes a plan), `owner`,
    /// `waiting_on` (you, review, ci, or another plan), `task`, and `pr`, which goes in the
    /// `repos:` entry of the worktree you're in (or the plan's only entry). An empty value
    /// clears a field. Inside a worktree a plan claims, the plan can be left out.
    #[command(
        after_help = PLAN_SET_EXAMPLES,
        override_usage = "wb plan set [PLAN] <KEY=VALUE>..."
    )]
    Set {
        /// The plan (optional inside its worktree), then KEY=VALUE pairs.
        #[arg(value_name = "PLAN | KEY=VALUE", required = true)]
        args: Vec<String>,
    },
    /// Check off a step in a plan's Steps section, by number or by its text.
    #[command(
        after_help = PLAN_STEP_EXAMPLES,
        override_usage = "wb plan step [PLAN] <STEP>... [--undo]"
    )]
    Step {
        /// The plan (optional inside its worktree), then the steps: each a number, counting
        /// from 1, or text only it contains.
        #[arg(value_name = "PLAN | STEP", required = true, num_args = 1..)]
        args: Vec<String>,
        /// Uncheck it instead.
        #[arg(long)]
        undo: bool,
    },
    /// Mark a plan done (or abandoned), log it, and set its `updated` date.
    ///
    /// Runs your `post_plan_done` hooks afterwards. Fill in the plan's Outcome section, and
    /// remove its finished worktrees with `wb clean`.
    #[command(after_help = PLAN_DONE_EXAMPLES)]
    Done {
        /// The plan: a file name, the slug after the date, or a unique part of either.
        /// Inside a worktree a plan claims, that plan.
        plan: Option<String>,
        /// Mark it abandoned instead of done.
        #[arg(long)]
        abandoned: bool,
        /// The log entry to add (default: "Plan done." or "Plan abandoned.").
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
        /// Who's writing: a person, or the agent's name.
        #[arg(long, env = "WORKBAY_AUTHOR", hide_env = true)]
        author: Option<String>,
    },
    /// Check where plans and git disagree, and say how to fix each one.
    ///
    /// Looks for commits newer than a plan's last progress log entry, done plans with
    /// work on no remote, plans naming worktrees that don't exist, plan edits not
    /// committed to the workspace, and worktrees no plan claims. Offline. Exits 1 when it
    /// finds any, so scripts can act on it.
    Check {
        /// Only this plan (default: every plan, and worktrees no plan claims).
        plan: Option<String>,

        /// Run as an agent hook: read the hook's JSON from stdin and remind about
        /// unlogged commits. On `Stop`, exit 2 with the reminder on stderr, once per new
        /// commit; on `PreCompact`, print instructions for the summary and exit 0. Never
        /// fails.
        #[arg(long, conflicts_with = "plan")]
        hook: bool,
    },
}

#[derive(Debug, Args)]
pub struct CleanArgs {
    /// List what would be removed, and why, without removing anything.
    #[arg(long)]
    pub dry_run: bool,

    /// Don't ask GitHub which pull requests are merged (no network).
    #[arg(long)]
    pub offline: bool,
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
    /// Set one setting in the config file (`branch_prefix` or `template`), keeping the rest.
    #[command(after_help = CONFIG_SET_EXAMPLES)]
    Set {
        /// The setting.
        key: String,
        /// Its new value ("" for none).
        value: String,
    },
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
