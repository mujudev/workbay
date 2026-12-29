//! `wb doctor`: check your setup and the current workspace, and say how to fix what's
//! wrong. Exits non-zero only for problems that break workbay.

use std::path::Path;
use std::process::ExitCode;
use std::{env, fs};

use anyhow::Result;

use crate::cli::DoctorArgs;
use crate::commands::status::{self, Network};
use crate::commands::{external, skill};
use crate::config::{Config, PlansConfig, PrefixSource};
use crate::state::State;
use crate::template::Template;
use crate::ui::Check;
use crate::workspace::Workspace;
use crate::{
    config, doc_checks, doc_types, git, github, plan_state, plans, shell, state, ui, workspace,
    worktree_files,
};

const MIN_GIT: (u32, u32) = (2, 17);

pub fn run(args: &DoctorArgs) -> Result<ExitCode> {
    let mut report = Report::default();
    tools(&mut report);
    println!();
    let config = settings(&mut report);
    if let Some(root) = workspace::find_root(&env::current_dir()?) {
        println!();
        current_workspace(&mut report, &root, config.as_ref(), args.strict);
    }
    Ok(if report.failures > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

#[derive(Default)]
struct Report {
    failures: usize,
}

impl Report {
    fn check(&mut self, outcome: Check, message: impl std::fmt::Display) {
        if outcome == Check::Fail {
            self.failures += 1;
        }
        ui::check(outcome, message);
    }
}

fn tools(report: &mut Report) {
    ui::heading("Tools");
    match git::version() {
        Some(version) if version >= MIN_GIT => {
            report.check(Check::Ok, format_args!("git {}.{}", version.0, version.1));
        }
        Some(version) => report.check(
            Check::Fail,
            format_args!(
                "git {}.{} is too old; workbay needs {}.{} or newer",
                version.0, version.1, MIN_GIT.0, MIN_GIT.1
            ),
        ),
        None => report.check(Check::Fail, "git isn't installed or doesn't run"),
    }
    if !github::is_available() {
        report.check(
            Check::Warn,
            "gh isn't installed: PR status, `wb worktree new --pr`, and `wb backup` need it (https://cli.github.com)",
        );
    } else if !github::is_authenticated() {
        report.check(Check::Warn, "gh isn't logged in: run `gh auth login`");
    } else {
        report.check(Check::Ok, "gh is installed and logged in");
    }
    match external::find_on_path("wb") {
        Some(path) => report.check(
            Check::Ok,
            format_args!("wb is on your PATH ({})", path.display()),
        ),
        None => report.check(
            Check::Warn,
            "wb isn't on your PATH, so agent hooks that run `wb brief` will fail",
        ),
    }
    if shell::is_active() {
        report.check(Check::Ok, "shell integration is active");
    } else {
        report.check(
            Check::Warn,
            format_args!(
                "shell integration isn't active: add {} so wb can change directory",
                shell::setup_line()
            ),
        );
    }
    agent_skill(report);
    let plugins = external::plugins();
    if !plugins.is_empty() {
        report.check(Check::Ok, format_args!("plugins: {}", plugins.join(", ")));
    }
}

fn agent_skill(report: &mut Report) {
    let installed = skill::installed();
    if installed.is_empty() {
        report.check(
            Check::Info,
            "no agent skill installed (`wb skill install` teaches coding agents to use wb)",
        );
    }
    for copy in installed {
        if copy.current {
            report.check(
                Check::Ok,
                format_args!(
                    "agent skill for {} is current ({})",
                    copy.target,
                    copy.dir.display()
                ),
            );
        } else {
            report.check(
                Check::Warn,
                format_args!(
                    "agent skill for {} ({}) doesn't match wb {}; run `wb skill install`",
                    copy.target,
                    copy.dir.display(),
                    env!("CARGO_PKG_VERSION")
                ),
            );
        }
    }
}

fn settings(report: &mut Report) -> Option<Config> {
    ui::heading("Config");
    let path = match config::path() {
        Ok(path) => path,
        Err(err) => {
            report.check(Check::Fail, format_args!("{err:#}"));
            return None;
        }
    };
    let config = match Config::load() {
        Ok(config) => config,
        Err(err) => {
            report.check(Check::Fail, format_args!("{err:#}"));
            return None;
        }
    };
    if path.exists() {
        report.check(Check::Ok, format_args!("config file {}", path.display()));
    } else {
        report.check(
            Check::Ok,
            "no config file, so the defaults apply (`wb config init` writes one)",
        );
    }
    match Template::load(&config.template) {
        Ok(template) => report.check(
            Check::Ok,
            format_args!(
                "default template '{}' ({})",
                template.name,
                template.source.describe()
            ),
        ),
        Err(err) => report.check(Check::Fail, format_args!("default template: {err:#}")),
    }
    // In a workspace that recorded a prefix, its section says what yours not being set
    // means there: this one would repeat it.
    let recorded = env::current_dir()
        .ok()
        .and_then(|dir| workspace::find_root(&dir))
        .and_then(|root| Workspace::open(&root).ok())
        .and_then(|workspace| worktree_files::recorded_prefix(&workspace).ok().flatten());
    match config.branch_prefix_for(recorded.as_deref()) {
        Ok(prefix) if prefix.source == PrefixSource::Workspace => {}
        Ok(prefix) if prefix.source == PrefixSource::None => {
            report.check(Check::Warn, prefix.describe());
        }
        Ok(prefix) => report.check(Check::Ok, prefix.describe()),
        Err(err) => report.check(Check::Fail, format_args!("{err:#}")),
    }
    Some(config)
}

fn current_workspace(report: &mut Report, root: &Path, config: Option<&Config>, strict: bool) {
    let workspace = match Workspace::open(root) {
        Ok(workspace) => workspace,
        Err(err) => {
            ui::heading("Workspace");
            report.check(Check::Fail, format_args!("{err:#}"));
            return;
        }
    };
    ui::heading(format_args!(
        "Workspace {} ({})",
        workspace.name(),
        root.display()
    ));
    match State::load(root) {
        Ok(Some(state)) if state.workbay_version == env!("CARGO_PKG_VERSION") => {
            report.check(Check::Ok, "template baseline is current");
        }
        Ok(Some(state)) => report.check(
            Check::Warn,
            format_args!(
                "last rendered by workbay {}; run `wb upgrade` for template changes",
                state.workbay_version
            ),
        ),
        Ok(None) => report.check(
            Check::Warn,
            "no template baseline yet; run `wb upgrade` to record one",
        ),
        Err(err) => report.check(Check::Fail, format_args!("{err:#}")),
    }
    let table = &workspace.manifest.workspace;
    match Template::load(&table.template).and_then(|t| {
        t.choose_layers(table.layers.as_deref(), &[], &[])
            .map(|_| t)
    }) {
        Ok(template) => report.check(
            Check::Ok,
            format_args!("template '{}' and its layers load", template.name),
        ),
        Err(err) => report.check(Check::Fail, format_args!("{err:#}")),
    }
    if state::upgrade_diff_path(root).exists() {
        report.check(
            Check::Warn,
            format_args!(
                "{}/{} has template changes to reconcile",
                state::DIR_NAME,
                state::UPGRADE_DIFF
            ),
        );
    }
    procedures(report, root);
    scope(report, root);
    // The workspace's branches are prefixed and you have no prefix: new branches are refused.
    if let Some(config) = config
        && let Ok(recorded) = worktree_files::recorded_prefix(&workspace)
        && let Ok(prefix) = config.branch_prefix_for(recorded.as_deref())
        && prefix.source == PrefixSource::Workspace
    {
        report.check(Check::Warn, prefix.describe());
    }
    repo_checks(report, &workspace);
    plan_checks(report, &workspace, config);
    documents(report, &workspace, strict);
    if let Some(config) = config
        && let Ok(renderer) = worktree_files::Renderer::for_workspace(&workspace, config)
    {
        for (worktree, file) in worktree_files::missing(&workspace, &renderer) {
            report.check(
                Check::Warn,
                format_args!("{worktree} is missing {file}; `wb upgrade` adds it"),
            );
        }
    }
    if config.is_none() {
        report.check(
            Check::Warn,
            "skipped config-dependent checks because the config didn't load",
        );
    }
}

/// The Claude layer's `/catchup` and `/wrap` follow sections of AGENTS.md. A template that
/// replaces AGENTS.md can leave them out, which leaves the commands with nothing to do.
fn procedures(report: &mut Report, root: &Path) {
    let read = |relative: &str| {
        workspace::reject_symlinks(root, Path::new(relative))
            .ok()
            .and_then(|()| fs::read_to_string(root.join(relative)).ok())
    };
    let agents = read("AGENTS.md").unwrap_or_default();
    for (command, section) in [("catchup", "Catching up"), ("wrap", "Wrapping up")] {
        let follows = read(&format!(".claude/commands/{command}.md"))
            .is_some_and(|text| text.contains(&format!("\"{section}\"")));
        if follows && !agents.contains(&format!("### {section}")) {
            report.check(
                Check::Warn,
                format_args!(
                    "/{command} follows the \"{section}\" section of AGENTS.md, which it doesn't have; \
                     copy it from the default template's AGENTS.md (`wb template eject default --as reference`)"
                ),
            );
        }
    }
}

/// Where plans and git disagree (`wb plan check`), as warnings.
fn drift(
    report: &mut Report,
    workspace: &Workspace,
    plans: &[plans::Plan],
    config: Option<&Config>,
) {
    let Ok(rows) = status::collect(workspace, Network::Offline) else {
        return;
    };
    let idle_days = config.map_or(PlansConfig::default().idle_days, |c| c.plans.idle_days);
    let (views, unclaimed) = plan_state::by_plan(workspace, plans, &rows, idle_days);
    for finding in plan_state::findings(&views, &unclaimed) {
        report.check(Check::Warn, finding);
    }
    for finding in plan_state::main_clone_edits(workspace, &rows) {
        report.check(Check::Warn, finding);
    }
}

/// Repos listed and not cloned, not published yet, or with no remote (their commits
/// exist only on this machine).
fn repo_checks(report: &mut Report, workspace: &Workspace) {
    let cloned =
        |repo: &&crate::manifest::Repo| workspace.repo_dir(&repo.name).join(".git").exists();
    let repos = &workspace.manifest.repos;
    let missing: Vec<&str> = repos
        .iter()
        .filter(|repo| !cloned(repo) && !repo.url.is_empty())
        .map(|repo| repo.name.as_str())
        .collect();
    let unpublished: Vec<&str> = repos
        .iter()
        .filter(|repo| !cloned(repo) && repo.url.is_empty())
        .map(|repo| repo.name.as_str())
        .collect();
    if missing.is_empty() && unpublished.is_empty() {
        report.check(
            Check::Ok,
            format_args!("{} cloned", ui::count(repos.len(), "repo", "repos")),
        );
    }
    if !missing.is_empty() {
        report.check(
            Check::Warn,
            format_args!("not cloned: {}; run `wb sync`", missing.join(", ")),
        );
    }
    if !unpublished.is_empty() {
        report.check(
            Check::Warn,
            format_args!(
                "not published yet: {} (started on someone's machine with `wb repo new`); once \
                 it exists, `wb repo add <url> --name <name>`",
                unpublished.join(", ")
            ),
        );
    }
    for repo in repos.iter().filter(cloned) {
        if !git::has_remote(&workspace.repo_dir(&repo.name)) {
            report.check(
                Check::Warn,
                format_args!(
                    "repos/{name} has no remote, so its commits exist only on this machine; \
                     create it wherever you host code, then `wb repo add <url> --name {name}`",
                    name = repo.name
                ),
            );
        }
    }
}

/// The default template's placeholder for AGENTS.md's Scope line.
const SCOPE_PLACEHOLDER: &str =
    "**Scope:** One line describing what belongs in this workspace and what doesn't.";

/// Agents read AGENTS.md's Scope line to decide what belongs here: the template's
/// placeholder tells them nothing.
fn scope(report: &mut Report, root: &Path) {
    if workspace::reject_symlinks(root, Path::new("AGENTS.md")).is_ok()
        && fs::read_to_string(root.join("AGENTS.md"))
            .is_ok_and(|text| text.contains(SCOPE_PLACEHOLDER))
    {
        report.check(
            Check::Warn,
            "AGENTS.md: the Scope line is still the template's; say in one line what belongs in \
             this workspace and what doesn't (agents propose it to the user)",
        );
    }
}

/// The document checks (`doc_checks`), as warnings; with `--strict`, gaps in strict
/// types are failures.
fn documents(report: &mut Report, workspace: &Workspace, strict: bool) {
    let types = match doc_types::for_workspace(&workspace.root) {
        Ok((types, _)) => types,
        Err(err) => {
            // Still check plans, and everything that doesn't depend on the types.
            report.check(Check::Warn, format_args!("{err:#}"));
            doc_types::builtin()
        }
    };
    let (findings, documents) = doc_checks::check(&workspace.root, &types);
    if findings.is_empty() {
        report.check(
            Check::Ok,
            format_args!(
                "{}; documents, links, and files look fine",
                ui::count(documents, "typed document", "typed documents")
            ),
        );
    }
    for finding in findings {
        if strict && finding.strict {
            report.check(Check::Fail, finding);
        } else if finding.strict {
            report.check(
                Check::Warn,
                format_args!("{finding} (fails `wb doctor --strict`)"),
            );
        } else {
            report.check(Check::Warn, finding);
        }
    }
}

/// Log lines that aren't entries, and drift. Plans whose frontmatter doesn't parse are
/// reported with the other documents.
fn plan_checks(report: &mut Report, workspace: &Workspace, config: Option<&Config>) {
    match plans::load_all(&workspace.root) {
        Ok(plans) => {
            for plan in &plans {
                for line in &plan.bad_log_lines {
                    report.check(
                        Check::Warn,
                        format_args!(
                            "notes/plans/{}: this Progress log line isn't a log entry \
                             (`- YYYY-MM-DD (author): text`): {line}",
                            plan.file_name
                        ),
                    );
                }
            }
            drift(report, workspace, &plans, config);
        }
        Err(err) => report.check(Check::Warn, format_args!("couldn't read plans: {err:#}")),
    }
}
