//! `wb brief`: a short, offline snapshot of the workspace for the start of an agent
//! session (the Claude Code layer runs it from a `SessionStart` hook). It's fast, and it
//! never fails: problems are reported in its output.

use std::fmt::Write as _;

use anyhow::Result;

use crate::commands::status;
use crate::commands::status::Network;
use crate::workspace::Workspace;
use crate::{git, plans, state};

pub fn run() {
    match render() {
        Ok(text) => anstream::print!("{text}"),
        Err(err) => println!("wb brief: {err:#}"),
    }
}

fn render() -> Result<String> {
    let workspace = Workspace::discover()?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "## Workspace snapshot: {} (from `wb brief` at session start)\n",
        workspace.name()
    );

    let plans = plans::load_all(&workspace.plans_dir())?;
    out.push_str("Open plans (notes/plans/):\n");
    let mut any_open = false;
    for plan in plans.iter().filter(|plan| plan.is_open()) {
        let updated = plan.meta.updated.as_deref().unwrap_or("?");
        let _ = writeln!(
            out,
            "- {} [{}, updated {updated}] {}",
            plan.file_name,
            plan.status(),
            plan.title
        );
        any_open = true;
    }
    if !any_open {
        out.push_str("- none\n");
    }

    out.push_str("\nRepos and worktrees:\n");
    match status::collect(&workspace, Network::Offline) {
        Ok(rows) if rows.is_empty() => out.push_str("    no repos cloned yet\n"),
        Ok(rows) => {
            for line in status::table(&rows).lines() {
                let _ = writeln!(out, "    {line}");
            }
        }
        Err(err) => {
            let _ = writeln!(out, "    couldn't read repo status: {err:#}");
        }
    }

    let mut attention: Vec<String> = Vec::new();
    if state::upgrade_diff_path(&workspace.root).exists() {
        attention.push(format!(
            "{}/{} has template changes to reconcile (see AGENTS.md).",
            state::DIR_NAME,
            state::UPGRADE_DIFF
        ));
    }
    if let Ok(changes) = git::change_count(&workspace.root, git::Untracked::Include)
        && changes > 0
    {
        attention.push(format!(
                "{changes} uncommitted workspace file(s); they may belong to another agent, so don't commit them blindly."
            ));
    }
    for plan in &plans {
        if let Some(problem) = &plan.problem {
            attention.push(format!("notes/plans/{}: {problem}", plan.file_name));
        }
    }
    if !attention.is_empty() {
        out.push_str("\nNeeds attention:\n");
        for item in attention {
            let _ = writeln!(out, "- {item}");
        }
    }
    Ok(out)
}
