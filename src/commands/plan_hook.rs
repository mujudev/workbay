//! `wb plan check --hook`: reminders for agent hooks, so sessions log their commits
//! without anyone asking. It reads the hook's JSON from stdin (Claude Code's format:
//! `hook_event_name`, `cwd`, `stop_hook_active`) and looks only at unlogged commits, in
//! the worktree the session is in, or in every plan at the workspace root.
//!
//! - `Stop` (and anything else): exits 2 with the reminder on stderr, which keeps the agent
//!   working and tells it why. Once per new commit: the HEAD it reminded about is kept
//!   in the clone's `.git/workbay/` (`records`), so commits another session made don't
//!   nag every turn. Never when the agent is already continuing because of a stop hook.
//! - `PreCompact`: prints instructions for the compaction summary and exits 0. Blocking
//!   would only skip the compaction, not make the agent log first.
//!
//! A hook must never break the agent: any error means no output and exit 0.

use std::env;
use std::fmt::Write as _;
use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use serde::Deserialize;

use crate::commands::status::{self, Network, Row};
use crate::config::{Config, PlansConfig};
use crate::plan_state::{self, Drift, PlanView};
use crate::workspace::{self, Workspace};
use crate::{git, plans, records};

#[derive(Debug, Default, Deserialize)]
struct Input {
    #[serde(default)]
    hook_event_name: String,
    #[serde(default)]
    cwd: Option<PathBuf>,
    #[serde(default)]
    stop_hook_active: bool,
}

/// One unlogged-commit finding, with what's needed to remember the reminder.
struct Finding<'a> {
    message: String,
    row: Option<&'a Row>,
}

pub fn run() -> ExitCode {
    let input = read_input();
    if input.stop_hook_active {
        return ExitCode::SUCCESS;
    }
    let dir = input
        .cwd
        .filter(|dir| dir.is_absolute() && dir.is_dir())
        .or_else(|| env::current_dir().ok());
    let Some(dir) = dir else {
        return ExitCode::SUCCESS;
    };
    let Some(workspace) = workspace::find_root(&dir).and_then(|root| Workspace::open(&root).ok())
    else {
        return ExitCode::SUCCESS;
    };
    let (Ok(plans), Ok(rows)) = (
        plans::load_all(&workspace.root),
        status::collect(&workspace, Network::Offline),
    ) else {
        return ExitCode::SUCCESS;
    };
    let idle_days = Config::load().map_or(PlansConfig::default().idle_days, |c| c.plans.idle_days);
    let (views, _) = plan_state::by_plan(&workspace, &plans, &rows, idle_days);
    let here = plan_state::current_worktree(&workspace, &rows, &dir);
    let mine: Vec<&PlanView<'_>> = views
        .iter()
        .filter(|view| here.is_none_or(|row| view.rows.iter().any(|r| r.path == row.path)))
        .collect();
    let findings: Vec<Finding<'_>> = mine
        .iter()
        .flat_map(|view| {
            view.drift.iter().filter_map(|drift| match drift {
                Drift::UnloggedCommits { worktree, .. } => Some(Finding {
                    message: drift.describe(view.plan),
                    row: view.rows.iter().copied().find(|row| &row.path == worktree),
                }),
                _ => None,
            })
        })
        .collect();
    // In a worktree session: its plan's edits not committed to the workspace (a
    // `wb plan note` leaves one), which the session can't see from the worktree's git.
    let unsaved: Vec<(String, &PlanView<'_>)> = match here {
        Some(_) => mine
            .iter()
            .filter(|view| view.drift.iter().any(|d| matches!(d, Drift::UnsavedEdits)))
            .map(|view| (Drift::UnsavedEdits.describe(view.plan), *view))
            .collect(),
        None => Vec::new(),
    };

    if input.hook_event_name == "PreCompact" {
        print!("{}", pre_compact(&mine, &findings));
        return ExitCode::SUCCESS;
    }
    let fresh: Vec<&Finding<'_>> = findings
        .iter()
        .filter(|finding| remind(&workspace, finding.row))
        .collect();
    let fresh_unsaved: Vec<&String> = unsaved
        .iter()
        .filter(|(_, view)| here.is_some_and(|row| remind_unsaved(&workspace, row, view.plan)))
        .map(|(message, _)| message)
        .collect();
    if fresh.is_empty() && fresh_unsaved.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut text = String::new();
    if !fresh.is_empty() {
        text.push_str(
            "Before you finish: these commits aren't in their plan's progress log yet.\n",
        );
        for finding in &fresh {
            let _ = writeln!(text, "- {}", finding.message);
        }
        text.push_str(
            "Log what they did and what's next, then finish. If another session made them, \
             say so and finish: this reminder doesn't repeat for these commits.\n",
        );
    }
    if !fresh_unsaved.is_empty() {
        text.push_str("Before you finish: commit the plan edits, so other sessions see them.\n");
        for message in &fresh_unsaved {
            let _ = writeln!(text, "- {message}");
        }
        text.push_str("This reminder doesn't repeat until the plan changes again.\n");
    }
    eprint!("{text}");
    ExitCode::from(2)
}

fn read_input() -> Input {
    let mut text = String::new();
    if io::stdin().is_terminal() || io::stdin().read_to_string(&mut text).is_err() {
        return Input::default();
    }
    serde_json::from_str(&text).unwrap_or_default()
}

fn pre_compact(views: &[&PlanView<'_>], findings: &[Finding<'_>]) -> String {
    let mut text = String::from(
        "In the summary, keep the plan this session works from (its notes/plans/ path) \
         and its exact next step.",
    );
    if let [view] = views {
        let _ = write!(
            text,
            " This session's plan: notes/plans/{}.",
            view.plan.file_name
        );
    }
    text.push('\n');
    if !findings.is_empty() {
        text.push_str(
            "Also keep that these commits aren't logged yet, and log them after compacting:\n",
        );
        for finding in findings {
            let _ = writeln!(text, "- {}", finding.message);
        }
    }
    text
}

/// Whether to remind about `plan`'s uncommitted edits: only when they're exactly what this
/// worktree's own `wb plan` command last wrote (another session's edits aren't this one's
/// to commit), and once per state of the file, kept per plan. Quiet when it can't tell.
fn remind_unsaved(workspace: &Workspace, row: &Row, plan: &plans::Plan) -> bool {
    let Some(hash) = plan_state::plan_file_hash(workspace, &plan.file_name) else {
        return false;
    };
    let path = workspace.root.join(&row.path);
    let entry = |name| records::get_entry(workspace, &row.repo, name, &path, &plan.file_name);
    if entry(records::WRITTEN).as_deref() != Some(hash.as_str())
        || entry(records::UNSAVED).as_deref() == Some(hash.as_str())
    {
        return false;
    }
    records::set_entry(
        workspace,
        &row.repo,
        records::UNSAVED,
        &path,
        &plan.file_name,
        &hash,
    )
    .is_ok()
}

/// Whether to remind about `row`'s unlogged commits: only when its HEAD moved since the
/// last reminder, which it records. Quiet when it can't tell or can't record: a reminder
/// it can't remember would come back every turn.
fn remind(workspace: &Workspace, row: Option<&Row>) -> bool {
    let Some(row) = row else {
        return false;
    };
    let path = workspace.root.join(&row.path);
    let Ok(head) = git::head(&path) else {
        return false;
    };
    let head = head.trim();
    if records::get(workspace, &row.repo, records::REMINDED, &path).as_deref() == Some(head) {
        return false;
    }
    records::set(workspace, &row.repo, records::REMINDED, &path, head).is_ok()
}
