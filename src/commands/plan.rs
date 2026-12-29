//! `wb plan`: create, list, show, and update plans in `notes/plans/`.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Component, Path};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::cli::PlanCommand;
use crate::commands::status::{self, Network};
use crate::commands::{new, plan_hook, vars};
use crate::config::Config;
use crate::plans::{LogEntry, Plan};
use crate::workspace::Workspace;
use crate::{doc_types, git, hooks, json, plan_state, plans, state, ui, workspace};

pub fn run(command: &PlanCommand) -> Result<ExitCode> {
    // Before finding the workspace: a hook finds its own, and never fails.
    if let PlanCommand::Check { hook: true, .. } = command {
        return Ok(plan_hook::run());
    }
    let workspace = Workspace::discover()?;
    if let PlanCommand::Check { plan, .. } = command {
        return check(&workspace, plan.as_deref());
    }
    let result = match command {
        PlanCommand::New { title, task } => new(&workspace, title, task.as_deref()),
        PlanCommand::List { all, json } => list(&workspace, *all, *json),
        PlanCommand::Show { plan, log, json } => show(&workspace, plan.as_deref(), *log, *json),
        // With one argument, it's the message, and the plan is the one this worktree has.
        PlanCommand::Note { args, author } => match args.as_slice() {
            [plan, message] => note(&workspace, Some(plan), message, author.as_deref()),
            // clap takes one or two.
            [] | [_, _, ..] => unreachable!("wb plan note takes one or two arguments"),
            [message] => {
                // A plan's name alone is a forgotten message, not a one-word entry.
                let all = plans::load_all(&workspace.root)?;
                if all.iter().any(|known| plans::names(known, message)) {
                    bail!(
                        "the log entry is missing: `wb plan note {message} \"<what happened; what's next>\"`"
                    );
                }
                note(&workspace, None, message, author.as_deref())
            }
        },
        PlanCommand::Set { args } => set(&workspace, args),
        PlanCommand::Step { args, undo } => step(&workspace, args, *undo),
        PlanCommand::Done {
            plan,
            abandoned,
            note,
            author,
        } => done(
            &workspace,
            plan.as_deref(),
            *abandoned,
            note.as_deref(),
            author.as_deref(),
        ),
        PlanCommand::Check { .. } => unreachable!("handled above"),
    };
    result.map(|()| ExitCode::SUCCESS)
}

/// `wb plan new` is `wb new plan`.
fn new(workspace: &Workspace, title: &str, task: Option<&str>) -> Result<()> {
    new::create(workspace, doc_types::PLAN, title, task).map(|_| ())
}

/// The plan `query` names, or with none, the plan that claims the worktree wb runs in.
fn find_or_here(workspace: &Workspace, query: Option<&str>) -> Result<Plan> {
    if let Some(query) = query {
        return find(workspace, query);
    }
    let all = plans::load_all(&workspace.root)?;
    let here = std::env::current_dir()?;
    let Some(plan) = plan_state::claiming_plan_at(workspace, &all, &here) else {
        // Named, not assumed: a note in the wrong plan is worse than a second try.
        let mut open = all.iter().filter(|plan| plan.is_open());
        if let (Some(only), None) = (open.next(), open.next()) {
            bail!(
                "say which plan: this directory isn't in a worktree a plan claims, and the only \
                 open plan is {}",
                plans::slug_after_date(plans::command_name(only))
            );
        }
        bail!(
            "say which plan (`wb plan ls` lists them): this directory isn't in a worktree a plan claims"
        );
    };
    workspace::reject_symlinks(
        &workspace.root,
        Path::new(&format!("notes/plans/{}", plan.file_name)),
    )?;
    Ok(plan.clone())
}

/// The plan `query` names, among the workspace's plans.
pub fn find(workspace: &Workspace, query: &str) -> Result<Plan> {
    let all = plans::load_all(&workspace.root)?;
    let plan = plans::resolve(&all, query)?;
    workspace::reject_symlinks(
        &workspace.root,
        Path::new(&format!("notes/plans/{}", plan.file_name)),
    )?;
    Ok(plan.clone())
}

/// The workspace's plan template, or the built-in one if it has none.
fn read_template(workspace: &Workspace) -> Result<String> {
    let relative = format!("notes/plans/{}", plans::TEMPLATE_FILE);
    workspace::reject_symlinks(&workspace.root, Path::new(&relative))?;
    match fs::read_to_string(workspace.root.join(&relative)) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok(plans::FALLBACK_TEMPLATE.to_owned())
        }
        Err(err) => Err(err).with_context(|| format!("couldn't read {relative}")),
    }
}

/// Reads a plan, applies `change` to its text, and writes it back if it changed. Refuses
/// to go through symlinks, and to write a plan whose frontmatter `change` broke.
///
/// Several agents can edit plans at once, so the whole read-change-write holds a lock,
/// and the new text replaces the old in one rename: a reader never sees half a plan.
pub fn edit(
    workspace: &Workspace,
    plan: &Plan,
    change: impl FnOnce(&str) -> Result<String>,
) -> Result<()> {
    let relative = format!("notes/plans/{}", plan.file_name);
    workspace::reject_symlinks(&workspace.root, Path::new(&relative))?;
    let _lock = lock_notes(workspace)?;
    let path = workspace.root.join(&relative);
    let text = fs::read_to_string(&path).with_context(|| format!("couldn't read {relative}"))?;
    let updated = change(&text).with_context(|| format!("couldn't update {relative}"))?;
    if updated == text {
        return Ok(());
    }
    if plans::parse(plan.file_name.clone(), &text)
        .problem
        .is_none()
        && let Some(problem) = plans::parse(plan.file_name.clone(), &updated).problem
    {
        bail!("updating {relative} would break its frontmatter ({problem}); nothing was written");
    }
    let temp = path.with_file_name(format!(".{}.{}.tmp", plan.file_name, std::process::id()));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(updated.as_bytes())
                .and_then(|()| file.sync_all())
        })
        .and_then(|()| fs::rename(&temp, &path));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written.with_context(|| format!("couldn't write {relative}"))
}

/// An exclusive lock for editing plans and creating documents, released when the file is
/// dropped. It lives in the workspace's `.git` directory so it never shows up as a
/// change, or in `.workbay/` for a workspace without git.
pub fn lock_notes(workspace: &Workspace) -> Result<File> {
    let relative = if workspace.root.join(".git").is_dir() {
        Path::new(".git").join("workbay-plans.lock")
    } else {
        Path::new(state::DIR_NAME).join("plans.lock")
    };
    workspace::reject_symlinks(&workspace.root, &relative)?;
    let path = workspace.root.join(&relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("couldn't open {}", relative.display()))?;
    file.lock()
        .with_context(|| format!("couldn't lock {}", relative.display()))?;
    Ok(file)
}

/// The author for a log entry: `--author` (or `WORKBAY_AUTHOR`), else git's `user.name`.
fn author(workspace: &Workspace, given: Option<&str>) -> Option<String> {
    given
        .and_then(plans::clean_author)
        .or_else(|| git::user_name(&workspace.root).and_then(|name| plans::clean_author(&name)))
}

fn note(
    workspace: &Workspace,
    query: Option<&str>,
    message: &str,
    given: Option<&str>,
) -> Result<()> {
    if message.trim().is_empty() {
        bail!("the log entry is empty; say what happened and what's next");
    }
    let plan = find_or_here(workspace, query)?;
    let entry = LogEntry {
        date: plans::today(),
        author: author(workspace, given),
        text: message.trim().to_owned(),
    };
    edit(workspace, &plan, |text| {
        let text = plans::append_log(text, &entry);
        // A plan without frontmatter still gets its log entry.
        if plans::has_frontmatter(&text) {
            plans::set_field(&text, "updated", &entry.date)
        } else {
            Ok(text)
        }
    })?;
    plan_state::record_logged(workspace, &plan.file_name, &entry.date);
    plan_state::record_written(workspace, &plan.file_name);
    let relative = format!("notes/plans/{}", plan.file_name);
    ui::note(format_args!(
        "logged in {relative}; commit it: `{}`",
        plans::commit_command(
            &relative,
            "plan",
            &format!("{}: {}", plans::short_name(&plan), summary(message))
        )
    ));
    Ok(())
}

/// A log entry's first line, short enough for a commit message's subject: cut at a word.
fn summary(message: &str) -> String {
    let line = message.lines().next().unwrap_or_default().trim();
    let Some((end, _)) = line.char_indices().nth(50) else {
        return line.to_owned();
    };
    let cut = line[..end]
        .rfind(' ')
        .filter(|&space| space > 0)
        .unwrap_or(end);
    format!("{}…", line[..cut].trim_end_matches([',', ';', ':', ' ']))
}

/// The keys `wb plan set` takes.
const SETTABLE: [&str; 5] = ["status", "owner", "waiting_on", "task", "pr"];

fn set(workspace: &Workspace, args: &[String]) -> Result<()> {
    let (query, pairs) = match args.split_first() {
        Some((first, rest)) if !first.contains('=') => (Some(first.as_str()), rest),
        _ => (None, args),
    };
    if pairs.is_empty() {
        bail!("say what to set, as key=value: wb plan set <plan> status=active");
    }
    let mut changes: Vec<(&str, &str)> = Vec::new();
    for pair in pairs {
        let Some((key, value)) = pair.split_once('=') else {
            bail!("'{pair}' isn't key=value");
        };
        let value = value.trim();
        match key.trim() {
            "status" if matches!(value, "done" | "abandoned") => bail!(
                "finish a plan with `wb plan done` (or `--abandoned`): it also logs it and runs your hooks"
            ),
            "status" if !matches!(value, "draft" | "active" | "blocked") => {
                bail!("status must be draft, active, or blocked, not '{value}'")
            }
            key if SETTABLE.contains(&key) => changes.push((key, value)),
            key => bail!("can't set '{key}'; the keys are {}", SETTABLE.join(", ")),
        }
    }
    let plan = find_or_here(workspace, query)?;
    let dir = std::env::current_dir()?;
    let worktree = plan_state::worktree_at(workspace, &dir);
    let branch = worktree
        .as_ref()
        .and_then(|(_, _, path)| git::current_branch(path).ok().flatten());
    let here = worktree.as_ref().map(|(repo, relative, _)| plans::Here {
        repo,
        worktree: relative,
        branch: branch.as_deref(),
    });
    edit(workspace, &plan, |text| {
        let mut text = text.to_owned();
        for (key, value) in &changes {
            text = if *key == "pr" {
                plans::set_repo_field(&text, here.as_ref(), "pr", value)?
            } else {
                plans::set_field(&text, key, value)?
            };
        }
        plans::set_field(&text, "updated", &plans::today())
    })?;
    plan_state::record_written(workspace, &plan.file_name);
    let shown: Vec<String> = changes.iter().map(|(k, v)| format!("{k}={v}")).collect();
    ui::note(format_args!(
        "set {} in notes/plans/{}",
        shown.join(", "),
        plan.file_name
    ));
    Ok(())
}

fn step(workspace: &Workspace, args: &[String], undo: bool) -> Result<()> {
    // `[plan] <step>...`: with several arguments, the first is the plan unless it's a
    // step number (then the plan is this worktree's).
    let (query, selectors): (Option<&str>, &[String]) = match args {
        [] => bail!("say which step: `wb plan step [plan] <number or text>`"),
        [selector] => {
            // A plan's name alone is a forgotten step, not text to look for.
            if plans::load_all(&workspace.root)?
                .iter()
                .any(|known| plans::names(known, selector))
            {
                bail!("say which step: `wb plan step {selector} <number or text>`");
            }
            (None, args)
        }
        // Inside a worktree its plan claims, the first argument is a plan only when it
        // names one outright: `wb plan step parser lexer` there is two steps, not a plan
        // that happens to contain "parser".
        [first, rest @ ..] if first.parse::<usize>().is_err() => {
            let all = plans::load_all(&workspace.root)?;
            let here = std::env::current_dir()?;
            let in_claimed_worktree =
                plan_state::claiming_plan_at(workspace, &all, &here).is_some();
            if !in_claimed_worktree || all.iter().any(|known| plans::names(known, first)) {
                (Some(first.as_str()), rest)
            } else {
                (None, args)
            }
        }
        _ => (None, args),
    };
    let plan = find_or_here(workspace, query)?;
    let mut chosen = Vec::new();
    edit(workspace, &plan, |text| {
        let mut text = text.to_owned();
        for selector in selectors {
            let (updated, step) = plans::set_step(&text, selector, !undo)?;
            text = updated;
            chosen.push(format!("\"{step}\""));
        }
        if plans::has_frontmatter(&text) {
            plans::set_field(&text, "updated", &plans::today())
        } else {
            Ok(text)
        }
    })?;
    plan_state::record_written(workspace, &plan.file_name);
    let verb = if undo { "unchecked" } else { "checked off" };
    ui::note(format_args!(
        "{verb} {} in notes/plans/{}",
        chosen.join(", "),
        plan.file_name
    ));
    Ok(())
}

fn done(
    workspace: &Workspace,
    query: Option<&str>,
    abandoned: bool,
    message: Option<&str>,
    given: Option<&str>,
) -> Result<()> {
    let plan = find_or_here(workspace, query)?;
    let status = if abandoned { "abandoned" } else { "done" };
    if plan.status() == status {
        ui::note(format_args!(
            "notes/plans/{} is already {status}",
            plan.file_name
        ));
        return Ok(());
    }
    let default_message = if abandoned {
        "Plan abandoned."
    } else {
        "Plan done."
    };
    let entry = LogEntry {
        date: plans::today(),
        author: author(workspace, given),
        text: message
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or(default_message)
            .to_owned(),
    };
    warn_unlogged_in(workspace, &plan);
    let mut outcome_empty = false;
    edit(workspace, &plan, |text| {
        outcome_empty = outcome_is_empty(workspace, text);
        let mut text = plans::set_field(text, "status", status)?;
        // A finished plan waits on nothing.
        if plan
            .meta
            .waiting_on
            .as_deref()
            .is_some_and(|w| !w.is_empty())
        {
            text = plans::set_field(&text, "waiting_on", "")?;
        }
        let text = plans::set_field(&text, "updated", &entry.date)?;
        Ok(plans::append_log(&text, &entry))
    })?;
    plan_state::record_logged(workspace, &plan.file_name, &entry.date);
    plan_state::record_written(workspace, &plan.file_name);
    let relative = format!("notes/plans/{}", plan.file_name);
    ui::note(format_args!("marked {relative} {status}"));
    ui::note(format_args!(
        "commit it: `{}`",
        plans::commit_command(
            &relative,
            "plan",
            &format!("{} {status}", plans::short_name(&plan))
        )
    ));
    if !plan.open_steps.is_empty() {
        let count = plan.open_steps.len();
        let noun = if count == 1 { "step" } else { "steps" };
        ui::note(format_args!(
            "{count} open {noun} left unchecked: {}; check them off with `wb plan step`, or write down why they were dropped",
            plan.open_steps.join("; ")
        ));
    }
    if outcome_empty {
        ui::note(format_args!(
            "fill in its {} section: what shipped, what changed from the plan, and follow-ups",
            plans::OUTCOME_HEADING
        ));
    }
    if plan
        .meta
        .repos
        .iter()
        .flatten()
        .any(|r| r.worktree.is_some())
    {
        ui::note("`wb clean` removes its worktrees once their work is pushed");
    }
    let config = Config::load()?;
    hooks::run(
        "post_plan_done",
        &config.hooks.post_plan_done,
        &workspace.root,
        &[
            ("WORKBAY_ROOT", workspace.root.display().to_string()),
            ("WORKBAY_NAME", workspace.name().to_owned()),
            ("WORKBAY_PLAN", relative),
            ("WORKBAY_PLAN_STATUS", status.to_owned()),
        ],
    );
    Ok(())
}

/// Warns about commits in the plan's worktrees that are newer than its last log entry,
/// while there's still a chance to log them.
fn warn_unlogged_in(workspace: &Workspace, plan: &Plan) {
    for entry in plan.meta.repos.iter().flatten() {
        let (Some(repo), Some(worktree)) = (entry.repo.as_deref(), entry.worktree.as_deref())
        else {
            continue;
        };
        // Plan contents are untrusted: only a real repo name, and a plain path under
        // worktrees/.
        let relative = Path::new(worktree.trim_end_matches('/'));
        let is_plain_path = relative.starts_with("worktrees")
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        if vars::validate_name("repo", repo).is_err()
            || !is_plain_path
            || workspace::reject_symlinks(&workspace.root, relative).is_err()
        {
            continue;
        }
        let path = workspace.root.join(relative);
        let main = workspace.repo_dir(repo);
        if !path.is_dir() || !main.join(".git").exists() {
            continue;
        }
        if let Ok(default) = git::default_branch(&main) {
            warn_unlogged(
                workspace,
                plan,
                repo,
                &path,
                &workspace.relative(&path),
                &default,
            );
        }
    }
}

/// Warns when the worktree at `path` has commits its plan's progress log doesn't cover
/// (see `plan_state::unlogged_commits`).
pub fn warn_unlogged(
    workspace: &Workspace,
    plan: &Plan,
    repo: &str,
    path: &Path,
    relative: &str,
    default_branch: &str,
) {
    let unlogged = plan_state::unlogged_commits(workspace, plan, repo, path, default_branch);
    if unlogged > 0 {
        ui::warn(format_args!(
            "{relative}: {} newer than the last progress log entry in \
             notes/plans/{}; log what they did with `wb plan note {} \"...\"`",
            ui::count(unlogged, "commit", "commits"),
            plan.file_name,
            plans::command_name(plan)
        ));
    }
}

fn check(workspace: &Workspace, query: Option<&str>) -> Result<ExitCode> {
    let plans = plans::load_all(&workspace.root)?;
    let rows = status::collect(workspace, Network::Offline)?;
    let idle_days = Config::load()?.plans.idle_days;
    let (views, unclaimed) = plan_state::by_plan(workspace, &plans, &rows, idle_days);
    let findings = if let Some(query) = query {
        let plan = find(workspace, query)?;
        let view = views
            .iter()
            .find(|view| view.plan.file_name == plan.file_name);
        view.map(|view| plan_state::findings(std::slice::from_ref(view), &[]))
            .unwrap_or_default()
    } else {
        let mut findings = plan_state::findings(&views, &unclaimed);
        findings.extend(plan_state::main_clone_edits(workspace, &rows));
        findings
    };
    for finding in &findings {
        println!("{finding}");
    }
    // Offline: what the remotes have is what the last fetch saw.
    if findings.is_empty() {
        ui::note("no drift: the plans match git (as of the last fetch; `wb sync` fetches)");
        Ok(ExitCode::SUCCESS)
    } else {
        ui::note("as of the last fetch; `wb sync` fetches");
        Ok(ExitCode::FAILURE)
    }
}

/// Whether the plan's Outcome section is missing, empty, or still the template's text.
fn outcome_is_empty(workspace: &Workspace, text: &str) -> bool {
    let content = |text: &str| {
        plans::section(text, plans::OUTCOME_HEADING)
            .map(|lines| lines.join("\n").trim().to_owned())
            .unwrap_or_default()
    };
    let outcome = content(text);
    if outcome.is_empty() {
        return true;
    }
    let template = read_template(workspace).unwrap_or_else(|_| plans::FALLBACK_TEMPLATE.to_owned());
    outcome == content(&template)
}

#[derive(Serialize)]
struct Listed<'a> {
    path: String,
    title: &'a str,
    #[serde(flatten)]
    meta: &'a plans::Meta,
    problem: Option<&'a str>,
}

fn list(workspace: &Workspace, all: bool, json: bool) -> Result<()> {
    let plans = plans::load_all(&workspace.root)?;
    let shown: Vec<&Plan> = plans.iter().filter(|plan| all || plan.is_open()).collect();
    if json {
        let listed: Vec<Listed<'_>> = shown
            .iter()
            .map(|plan| Listed {
                path: format!("notes/plans/{}", plan.file_name),
                title: &plan.title,
                meta: &plan.meta,
                problem: plan.problem.as_deref(),
            })
            .collect();
        json::print_list("plans", &listed)?;
        return Ok(());
    }
    if shown.is_empty() {
        if all {
            ui::note("no plans yet; create one with `wb plan new \"<title>\"`");
        } else {
            ui::note("no open plans (`--all` includes done and abandoned ones)");
        }
        return Ok(());
    }
    let rows: Vec<Vec<String>> = shown
        .iter()
        .map(|plan| {
            vec![
                plan.file_name.clone(),
                plan.status().to_owned(),
                plan.meta.updated.clone().unwrap_or_else(|| "?".to_owned()),
                plan.title.clone(),
            ]
        })
        .collect();
    anstream::print!(
        "{}",
        ui::table(&["PLAN", "STATUS", "UPDATED", "TITLE"], &rows)
    );
    for plan in shown {
        if let Some(problem) = &plan.problem {
            ui::warn(format_args!("notes/plans/{}: {problem}", plan.file_name));
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Shown<'a> {
    path: String,
    title: &'a str,
    #[serde(flatten)]
    meta: &'a plans::Meta,
    open_steps: &'a [String],
    steps: &'a [plans::Step],
    log: &'a [LogEntry],
    problem: Option<&'a str>,
}

fn show(workspace: &Workspace, query: Option<&str>, log: usize, json: bool) -> Result<()> {
    let plan = find_or_here(workspace, query)?;
    let path = format!("notes/plans/{}", plan.file_name);
    if json {
        let shown = Shown {
            path,
            title: &plan.title,
            meta: &plan.meta,
            open_steps: &plan.open_steps,
            steps: &plan.steps,
            log: &plan.log,
            problem: plan.problem.as_deref(),
        };
        json::print(&shown)?;
        return Ok(());
    }
    if let Some(problem) = &plan.problem {
        ui::warn(format_args!("{path}: {problem}"));
    }
    let dash = |value: &Option<String>| {
        value
            .as_deref()
            .filter(|v| !v.is_empty())
            .unwrap_or("-")
            .to_owned()
    };
    let mut out = format!("{path}\n# {}\n\n", plan.title);
    let _ = writeln!(
        out,
        "status: {}   owner: {}   waiting on: {}   updated: {}",
        plan.status(),
        dash(&plan.meta.owner),
        dash(&plan.meta.waiting_on),
        dash(&plan.meta.updated),
    );
    if let Some(task) = plan.meta.task.as_deref().filter(|t| !t.is_empty()) {
        let _ = writeln!(out, "task: {task}");
    }
    let worktrees: Vec<Vec<String>> = plan
        .meta
        .repos
        .iter()
        .flatten()
        .filter(|entry| entry.repo.as_deref().is_some_and(|r| !r.starts_with('<')))
        .map(|entry| {
            vec![
                dash(&entry.repo),
                dash(&entry.branch),
                match entry.worktree.as_deref().filter(|w| !w.is_empty()) {
                    // Recorded, but not on this machine (a teammate's, or removed).
                    // Plan contents are untrusted: only a plain path in the workspace.
                    Some(worktree)
                        if Path::new(worktree)
                            .components()
                            .all(|c| matches!(c, Component::Normal(_)))
                            && workspace::reject_symlinks(&workspace.root, Path::new(worktree))
                                .is_ok_and(|()| !workspace.root.join(worktree).exists()) =>
                    {
                        format!("{worktree} (not here)")
                    }
                    _ => dash(&entry.worktree),
                },
                dash(&entry.pr),
            ]
        })
        .collect();
    if !worktrees.is_empty() {
        out.push('\n');
        out.push_str(&ui::table(
            &["REPO", "BRANCH", "WORKTREE", "PR"],
            &worktrees,
        ));
    }
    // Numbered as `wb plan step` counts them, done steps included.
    out.push_str("\nOpen steps:\n");
    let open: Vec<&plans::Step> = plan.steps.iter().filter(|step| !step.done).collect();
    if open.is_empty() {
        out.push_str("- none\n");
    }
    for step in open {
        let _ = writeln!(out, "{}. [ ] {}", step.number, step.text);
    }
    let shown = plan.log.len().min(log);
    let _ = writeln!(
        out,
        "\nProgress log (latest {shown} of {}):",
        plan.log.len()
    );
    for entry in &plan.log[plan.log.len() - shown..] {
        let mut lines = entry.text.lines();
        let first = lines.next().unwrap_or_default();
        let _ = match &entry.author {
            Some(author) => writeln!(out, "- {} ({author}): {first}", entry.date),
            None => writeln!(out, "- {}: {first}", entry.date),
        };
        for line in lines {
            let _ = writeln!(out, "  {line}");
        }
    }
    anstream::print!("{out}");
    Ok(())
}
