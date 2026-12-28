//! `wb brief`: a short, offline snapshot for the start of an agent session (the Claude
//! Code layer runs it from a `SessionStart` hook). Inside one of the workspace's
//! worktrees it's about the plan that owns that worktree; anywhere else in the
//! workspace, it's about the whole workspace. It's fast, and it never fails: problems
//! are reported in its output.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs};

use anyhow::Result;

use crate::commands::status;
use crate::commands::status::{Network, Row};
use crate::config::{Config, PlansConfig};
use crate::plan_state::State;
use crate::plans::Plan;
use crate::workspace::Workspace;
use crate::{doc_checks, git, plan_state, plans, state, ui, workspace};

/// How many progress log entries a worktree brief shows.
const LOG_ENTRIES: usize = 3;

pub fn run() {
    match render() {
        Ok(text) => anstream::print!("{text}"),
        Err(err) => println!("wb brief: {err:#}"),
    }
}

fn render() -> Result<String> {
    let workspace = Workspace::discover()?;
    let plans = plans::load_all(&workspace.root)?;
    let rows = status::collect(&workspace, Network::Offline);
    let here = env::current_dir()?;
    // A broken config is doctor's to report: the brief goes on with the defaults.
    let idle_days = Config::load().map_or(PlansConfig::default().idle_days, |c| c.plans.idle_days);
    // Without the repos' status, every worktree would look missing: no states or drift.
    let (views, unclaimed) = match rows.as_deref() {
        Ok(rows) => plan_state::by_plan(&workspace, &plans, rows, idle_days),
        Err(_) => (Vec::new(), Vec::new()),
    };
    let states: HashMap<&str, State> = views
        .iter()
        .map(|view| (view.plan.file_name.as_str(), view.state))
        .collect();
    let state = |plan: &Plan| {
        states.get(plan.file_name.as_str()).map_or_else(
            || plan.status().to_owned(),
            |state| state.label().to_owned(),
        )
    };
    let worktree = rows
        .as_ref()
        .ok()
        .and_then(|rows| plan_state::current_worktree(&workspace, rows, &here));
    let Some(row) = worktree else {
        let mut drift = plan_state::findings(&views, &unclaimed);
        if let Ok(rows) = &rows {
            drift.extend(plan_state::main_clone_edits(&workspace, rows));
        }
        let mut out = workspace_brief(&workspace, &plans, rows.as_deref(), &state, &drift);
        // Not drift: worktrees that exist, just not on this machine.
        let elsewhere = plan_state::elsewhere(&views);
        if !elsewhere.is_empty() {
            out.push_str("\nNot checked out on this machine:\n");
            for line in elsewhere {
                let _ = writeln!(out, "- {line}");
            }
        }
        return Ok(out);
    };
    // Only the drift of the plan that claims this worktree.
    let claimant = plans::claiming_plan(&plans, &row.repo, &row.path, row.branch.as_deref());
    let mine: Vec<_> = views
        .into_iter()
        .filter(|view| claimant.is_some_and(|p| p.file_name == view.plan.file_name))
        .collect();
    let drift = plan_state::findings(&mine, &[]);
    Ok(worktree_brief(&workspace, &plans, row, &state, &drift))
}

fn workspace_brief(
    workspace: &Workspace,
    plans: &[Plan],
    rows: Result<&[Row], &anyhow::Error>,
    state: &dyn Fn(&Plan) -> String,
    drift: &[String],
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "## Workspace snapshot: {} (from `wb brief` at session start)\n",
        workspace.name()
    );

    out.push_str("Open plans (notes/plans/):\n");
    let mut any_open = false;
    for plan in plans.iter().filter(|plan| plan.is_open()) {
        let updated = plan.meta.updated.as_deref().unwrap_or("?");
        let _ = writeln!(
            out,
            "- {} [{}, updated {updated}] {}",
            plan.file_name,
            state(plan),
            plan.title
        );
        any_open = true;
    }
    if !any_open {
        out.push_str("- none: start one with `wb plan new \"<title>\"`\n");
    }

    out.push_str("\nRepos and worktrees:\n");
    match rows {
        Ok([]) => out.push_str("    no repos cloned yet\n"),
        Ok(rows) => push_table(&mut out, rows),
        Err(err) => {
            let _ = writeln!(out, "    couldn't read repo status: {err:#}");
        }
    }

    let mut attention = workspace_attention(workspace);
    if let Ok(changes) = git::change_count(&workspace.root, git::Untracked::Include)
        && changes > 0
    {
        attention.push(format!(
            "{} in the workspace; they may belong to another agent, so don't commit them blindly.",
            ui::count(changes, "uncommitted file", "uncommitted files")
        ));
    }
    for plan in plans {
        if let Some(problem) = &plan.problem {
            attention.push(format!("notes/plans/{}: {problem}", plan.file_name));
        }
        attention.extend(placeholders(workspace, plan));
    }
    attention.extend_from_slice(drift);
    push_attention(&mut out, &attention);
    out
}

/// An active or blocked plan that still has the template's text in some sections.
fn placeholders(workspace: &Workspace, plan: &Plan) -> Option<String> {
    let relative = format!("{}/{}", plans::PLANS_DIR, plan.file_name);
    if !matches!(plan.status(), "active" | "blocked")
        || workspace::reject_symlinks(&workspace.root, Path::new(&relative)).is_err()
    {
        return None;
    }
    let text = fs::read_to_string(workspace.root.join(&relative)).ok()?;
    let sections = plans::placeholder_sections(&text, &plans::template_text(&workspace.root));
    (!sections.is_empty()).then(|| {
        format!(
            "{relative}: {}",
            doc_checks::placeholder_message(plan.status(), &sections, &relative)
        )
    })
}

fn worktree_brief(
    workspace: &Workspace,
    plans: &[Plan],
    row: &Row,
    state: &dyn Fn(&Plan) -> String,
    drift: &[String],
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "## Worktree snapshot: {} (from `wb brief` at session start)\n",
        row.path
    );
    let _ = writeln!(
        out,
        "Workspace {} at {}. Its AGENTS.md is how we work.\n",
        workspace.name(),
        workspace.root.display()
    );
    push_table(&mut out, std::slice::from_ref(row));
    out.push('\n');

    let plan = plans::claiming_plan(plans, &row.repo, &row.path, row.branch.as_deref());
    let mut attention = workspace_attention(workspace);
    match plan {
        Some(plan) => {
            push_plan(&mut out, plan, &state(plan));
            if let Some(problem) = &plan.problem {
                attention.push(format!("notes/plans/{}: {problem}", plan.file_name));
            }
            attention.extend(placeholders(workspace, plan));
        }
        None => out.push_str(
            "No plan claims this worktree. Before working here, find its plan in `wb plan ls` \
             (or start one with `wb plan new \"<title>\"`) and add this worktree to its \
             `repos:` block.\n",
        ),
    }

    let others = plans
        .iter()
        .filter(|other| other.is_open() && plan.is_none_or(|p| p.file_name != other.file_name))
        .count();
    if others > 0 {
        let _ = writeln!(
            out,
            "\n{}: `wb brief` at the workspace root lists them.",
            ui::count(others, "other open plan", "other open plans")
        );
    }
    attention.extend_from_slice(drift);
    push_attention(&mut out, &attention);
    out
}

/// Who keeps the plan's fields current (AGENTS.md: its main session), from `owner` and
/// this session's author (`WORKBAY_AUTHOR`).
fn main_session(plan: &Plan) -> String {
    let name = plans::command_name(plan);
    let owner = plan
        .meta
        .owner
        .as_deref()
        .map(str::trim)
        .filter(|owner| !owner.is_empty());
    let me = env::var("WORKBAY_AUTHOR")
        .ok()
        .and_then(|author| plans::clean_author(&author));
    match (owner, me) {
        (None, _) => format!(
            "No owner yet: a session working on this plan is its main session; claim it with \
             `wb plan set {name} owner=<your name>`."
        ),
        // Every session of one agent shares its author name, so the name alone can't
        // tell this session from the one that claimed the plan.
        (Some(owner), Some(me)) if owner.eq_ignore_ascii_case(&me) => format!(
            "{owner} owns this plan, and that's your name: if you're the session that \
             claimed it (the one the user works with), keep its status, steps, and `repos:` \
             current (`wb plan set`, `wb plan step`); a subagent or other session only adds \
             progress log entries."
        ),
        (Some(owner), _) => format!(
            "{owner} owns this plan: unless that's you, only add progress log entries, and \
             report the rest back."
        ),
    }
}

fn push_plan(out: &mut String, plan: &Plan, state: &str) {
    let updated = plan.meta.updated.as_deref().unwrap_or("?");
    let _ = writeln!(
        out,
        "Plan: notes/plans/{} [{state}, updated {updated}] {}",
        plan.file_name, plan.title
    );
    let field = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("-")
            .to_owned()
    };
    let _ = writeln!(
        out,
        "  owner: {}, waiting on: {}",
        field(plan.meta.owner.as_deref()),
        field(plan.meta.waiting_on.as_deref())
    );
    let _ = writeln!(out, "  {}", main_session(plan));
    if !plan.open_steps.is_empty() {
        // Numbered as `wb plan step` counts them.
        out.push_str("  Open steps (`wb plan step <n>` checks one off):\n");
        for step in plan.steps.iter().filter(|step| !step.done) {
            let _ = writeln!(out, "  {}. [ ] {}", step.number, step.text);
        }
    }
    if !plan.log.is_empty() {
        let start = plan.log.len().saturating_sub(LOG_ENTRIES);
        let _ = writeln!(
            out,
            "  Progress log (latest {} of {}):",
            plan.log.len() - start,
            plan.log.len()
        );
        for entry in &plan.log[start..] {
            let author = entry
                .author
                .as_deref()
                .map(|a| format!(" ({a})"))
                .unwrap_or_default();
            let mut lines = entry.text.lines();
            let _ = writeln!(
                out,
                "  - {}{author}: {}",
                entry.date,
                lines.next().unwrap_or_default()
            );
            for line in lines {
                let _ = writeln!(out, "    {line}");
            }
        }
    }
    // The name is untrusted, and this line is a command agents run.
    let _ = writeln!(
        out,
        "\nAfter each commit here, log it: wb plan note {} \"<what it did; what's next>\"",
        plans::command_name(plan)
    );
}

fn workspace_attention(workspace: &Workspace) -> Vec<String> {
    let mut attention = Vec::new();
    if state::upgrade_diff_path(&workspace.root).exists() {
        attention.push(format!(
            "{}/{} has template changes to reconcile (see AGENTS.md).",
            state::DIR_NAME,
            state::UPGRADE_DIFF
        ));
    }
    attention
}

fn push_table(out: &mut String, rows: &[Row]) {
    for line in status::table(rows).lines() {
        let _ = writeln!(out, "    {line}");
    }
}

fn push_attention(out: &mut String, attention: &[String]) {
    if !attention.is_empty() {
        out.push_str("\nNeeds attention:\n");
        for item in attention {
            let _ = writeln!(out, "- {item}");
        }
    }
}
