//! What each plan needs, worked out from its frontmatter, its worktrees' pull requests,
//! and their commits, instead of a field agents keep by hand: waiting on you, ready for
//! review, blocked, idle. Used by `wb status --by-plan` and `wb brief`.

use std::collections::HashMap;
use std::str::FromStr;

use serde::Serialize;

use crate::commands::status::Row;
use crate::git;
use crate::plans::{self, Plan};
use crate::workspace::Workspace;

/// A plan's state, most urgent first (the order `wb status --by-plan` sorts by).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// `waiting_on: you`.
    WaitingOnYou,
    /// `waiting_on: review`, or an open pull request on one of its worktrees.
    ReadyForReview,
    /// `status: blocked`, or waiting on CI or another plan.
    Blocked,
    /// Active, with no log entry, plan edit, or commit in its worktrees for a while.
    Idle,
    Active,
    Draft,
    Done,
    Abandoned,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::WaitingOnYou => "waiting on you",
            Self::ReadyForReview => "ready for review",
            Self::Blocked => "blocked",
            Self::Idle => "idle",
            Self::Active => "active",
            Self::Draft => "draft",
            Self::Done => "done",
            Self::Abandoned => "abandoned",
        }
    }
}

/// What git and the forge say about a plan's worktrees.
#[derive(Debug, Default)]
pub struct Activity {
    pub open_pull_request: bool,
    /// The newest commit on its worktrees' branches since the default branch (YYYY-MM-DD).
    pub last_commit: Option<String>,
}

/// The plan's state. `today` is YYYY-MM-DD; `idle_days` 0 means never idle.
pub fn state(plan: &Plan, activity: &Activity, today: &str, idle_days: u32) -> State {
    let status = plan.status();
    match status {
        "done" => return State::Done,
        "abandoned" => return State::Abandoned,
        _ => {}
    }
    let waiting_on = plan
        .meta
        .waiting_on
        .as_deref()
        .map(|w| w.trim().to_lowercase())
        .unwrap_or_default();
    match waiting_on.as_str() {
        "you" => return State::WaitingOnYou,
        "review" => return State::ReadyForReview,
        // CI, or another plan.
        "" => {}
        _ => return State::Blocked,
    }
    if status == "blocked" {
        return State::Blocked;
    }
    if activity.open_pull_request {
        return State::ReadyForReview;
    }
    if status == "draft" {
        return State::Draft;
    }
    let idle = idle_days > 0
        && last_activity(plan, activity)
            .and_then(|last| days_between(&last, today))
            .is_some_and(|days| days >= i64::from(idle_days));
    if status == "active" && idle {
        State::Idle
    } else {
        State::Active
    }
}

/// The plan's latest sign of life: its last log entry, its `updated` date, or the newest
/// commit in its worktrees (YYYY-MM-DD).
pub fn last_activity(plan: &Plan, activity: &Activity) -> Option<String> {
    let dates = [
        plan.log.last().map(|entry| entry.date.as_str()),
        plan.meta.updated.as_deref(),
        activity.last_commit.as_deref(),
    ];
    dates
        .into_iter()
        .flatten()
        .filter(|date| jiff::civil::Date::from_str(date).is_ok())
        .max()
        .map(str::to_owned)
}

fn days_between(from: &str, to: &str) -> Option<i64> {
    let from = jiff::civil::Date::from_str(from).ok()?;
    let to = jiff::civil::Date::from_str(to).ok()?;
    Some(i64::from(from.until(to).ok()?.get_days()))
}

/// One plan with the worktrees it claims.
#[derive(Debug)]
pub struct PlanView<'a> {
    pub plan: &'a Plan,
    pub state: State,
    pub last_activity: Option<String>,
    pub rows: Vec<&'a Row>,
}

/// Groups the worktree rows by the plan that claims them. Returns every open plan, plus
/// closed ones that still have worktrees, most urgent first; and the worktrees under
/// `worktrees/` that no plan claims.
pub fn by_plan<'a>(
    workspace: &Workspace,
    plans: &'a [Plan],
    rows: &'a [Row],
    idle_days: u32,
) -> (Vec<PlanView<'a>>, Vec<&'a Row>) {
    let today = plans::today();
    let mut claimed: HashMap<&str, Vec<&Row>> = HashMap::new();
    let mut unclaimed = Vec::new();
    for row in rows.iter().filter(|row| !row.main_clone) {
        match plans::claiming_plan(plans, &row.repo, &row.path, row.branch.as_deref()) {
            Some(plan) => claimed.entry(&plan.file_name).or_default().push(row),
            None if row.path.starts_with("worktrees/") => unclaimed.push(row),
            None => {}
        }
    }
    let mut defaults = HashMap::new();
    let mut views: Vec<PlanView<'a>> = plans
        .iter()
        .filter_map(|plan| {
            let rows = claimed.remove(plan.file_name.as_str()).unwrap_or_default();
            if !plan.is_open() && rows.is_empty() {
                return None;
            }
            let activity = activity(workspace, &rows, &mut defaults);
            Some(PlanView {
                plan,
                state: state(plan, &activity, &today, idle_days),
                last_activity: last_activity(plan, &activity),
                rows,
            })
        })
        .collect();
    // Stable: plans in the same state stay in file-name order.
    views.sort_by_key(|view| view.state);
    (views, unclaimed)
}

fn activity(
    workspace: &Workspace,
    rows: &[&Row],
    defaults: &mut HashMap<String, Option<String>>,
) -> Activity {
    let mut activity = Activity::default();
    for row in rows.iter().filter(|row| !row.missing) {
        activity.open_pull_request |= row.has_open_pull_request();
        let default = defaults
            .entry(row.repo.clone())
            .or_insert_with(|| git::default_branch(&workspace.repo_dir(&row.repo)).ok());
        let Some(default) = default else {
            continue;
        };
        let dates = git::commit_dates(
            &workspace.root.join(&row.path),
            &format!("origin/{default}..HEAD"),
        )
        .unwrap_or_default();
        if let Some(newest) = dates.into_iter().max() {
            activity.last_commit = activity.last_commit.max(Some(newest));
        }
    }
    activity
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(frontmatter: &str) -> Plan {
        plans::parse(
            "p.md".to_owned(),
            &format!(
                "---\n{frontmatter}\n---\n# P\n\n## Progress log\n\n- 2026-01-01: Plan created.\n"
            ),
        )
    }

    #[test]
    fn states_follow_the_frontmatter_then_git() {
        let quiet = Activity::default();
        let pr = Activity {
            open_pull_request: true,
            last_commit: None,
        };
        let today = "2026-01-05";
        for (frontmatter, activity, expected) in [
            ("status: active\nwaiting_on: you", &pr, State::WaitingOnYou),
            (
                "status: active\nwaiting_on: Review",
                &quiet,
                State::ReadyForReview,
            ),
            ("status: blocked", &pr, State::Blocked),
            ("status: active\nwaiting_on: ci", &pr, State::Blocked),
            (
                "status: active\nwaiting_on: 2026-01-01-other",
                &quiet,
                State::Blocked,
            ),
            ("status: active", &pr, State::ReadyForReview),
            ("status: draft", &quiet, State::Draft),
            ("status: active", &quiet, State::Active),
            ("status: done\nwaiting_on: you", &quiet, State::Done),
            ("status: abandoned", &quiet, State::Abandoned),
        ] {
            assert_eq!(
                state(&plan(frontmatter), activity, today, 7),
                expected,
                "{frontmatter}"
            );
        }
    }

    #[test]
    fn idle_counts_days_since_the_latest_sign_of_life() {
        let old = plan("status: active\nupdated: 2026-01-01");
        let quiet = Activity::default();
        assert_eq!(state(&old, &quiet, "2026-01-07", 7), State::Active);
        assert_eq!(state(&old, &quiet, "2026-01-08", 7), State::Idle);
        assert_eq!(state(&old, &quiet, "2026-01-08", 0), State::Active);
        let committed = Activity {
            open_pull_request: false,
            last_commit: Some("2026-01-06".to_owned()),
        };
        assert_eq!(state(&old, &committed, "2026-01-08", 7), State::Active);
        assert_eq!(
            last_activity(&old, &committed).as_deref(),
            Some("2026-01-06")
        );
    }
}
