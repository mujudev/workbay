//! What each plan needs, worked out from its frontmatter, its worktrees' pull requests,
//! and their commits, instead of a field agents keep by hand: waiting on you, ready for
//! review, blocked, idle. Used by `wb status --by-plan` and `wb brief`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::Serialize;

use crate::commands::status::Row;
use crate::plans::{self, Plan};
use crate::workspace::Workspace;
use crate::{git, records, ui};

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

/// Where a plan and git disagree. Worked out offline, except `MergedButOpen`, which needs
/// pull request states (`wb status --by-plan` without `--offline`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Drift {
    /// Commits in one of an open plan's worktrees dated after its last log entry.
    UnloggedCommits { worktree: String, commits: usize },
    /// A merged pull request on a plan that's still open.
    MergedButOpen {
        worktree: String,
        pull_request: String,
    },
    /// An open plan's worktree whose branch is merged into the default branch (seen
    /// offline, from the last fetch).
    MergedBranch { worktree: String, into: String },
    /// A done or abandoned plan's worktree with commits on no remote.
    UnpushedWork { worktree: String, commits: usize },
    /// An open plan names a worktree that doesn't exist.
    MissingWorktree {
        worktree: String,
        /// Its branch is here or on origin: it's only not checked out on this machine
        /// (a fresh clone, say), and `wb worktree new --plan` recreates it.
        #[serde(default)]
        recreatable: bool,
        /// git still lists it here: its directory was deleted on this machine, so it's
        /// drift, not a teammate's worktree.
        #[serde(default)]
        registered: bool,
    },
    /// The plan file has changes not committed to the workspace.
    UnsavedEdits,
}

impl Drift {
    /// A worktree that exists, just not on this machine (a teammate's, or one this clone
    /// hasn't recreated yet): information, not drift.
    pub fn is_elsewhere(&self) -> bool {
        matches!(
            self,
            Self::MissingWorktree {
                recreatable: true,
                registered: false,
                ..
            }
        )
    }

    /// What's wrong, and what to do about it.
    pub fn describe(&self, plan: &Plan) -> String {
        let file = format!("notes/plans/{}", plan.file_name);
        let name = plans::command_name(plan);
        let status = plan.status();
        match self {
            Self::UnloggedCommits { worktree, commits } => {
                let (pronoun, what) = if *commits == 1 {
                    ("it", "it did")
                } else {
                    ("them", "they did")
                };
                format!(
                    "{worktree}: {} newer than the last progress log entry in \
                     {file}; log {pronoun} with `wb plan note {name} \"<what {what}; what's next>\"`",
                    ui::count(*commits, "commit", "commits")
                )
            }
            Self::MergedButOpen {
                worktree,
                pull_request,
            } => format!(
                "{worktree}: pull request {pull_request} is merged, but {file} is still \
                 {status}; finish it with `wb plan done {name}`"
            ),
            Self::MergedBranch { worktree, into } => format!(
                "{worktree}: its branch is merged into {into}, but {file} is still {status}; \
                 finish it with `wb plan done {name}`"
            ),
            Self::UnpushedWork { worktree, commits } => format!(
                "{worktree}: {} on no remote, but {file} is {status}; push \
                 them or decide what to keep before removing the worktree",
                ui::count(*commits, "commit", "commits")
            ),
            Self::MissingWorktree {
                worktree,
                recreatable: true,
                registered,
            } => {
                let missing = if *registered {
                    "whose directory is gone"
                } else {
                    "which isn't checked out here"
                };
                format!(
                    "{file} names {worktree}, {missing}; `wb worktree new --plan {name}` \
                     recreates it"
                )
            }
            Self::MissingWorktree { worktree, .. } => {
                format!("{file} names {worktree}, which doesn't exist; fix its `repos:` block")
            }
            Self::UnsavedEdits => format!(
                "{file} has changes not committed to the workspace; commit it so other \
                 sessions see them: `{}`",
                plans::commit_command(
                    &file,
                    "plan",
                    &format!("{}: progress", plans::short_name(plan))
                )
            ),
        }
    }
}

/// The message for a worktree under `worktrees/` that no plan claims.
pub fn describe_unclaimed(row: &Row) -> String {
    format!(
        "{}: no plan claims it; add it to its plan's `repos:` block, or remove it",
        row.path
    )
}

/// The plan that claims the worktree `dir` is in (anywhere inside it), found from the
/// path alone: `worktrees/<repo>/<slug>` and its branch.
pub fn claiming_plan_at<'a>(
    workspace: &Workspace,
    plans: &'a [Plan],
    dir: &Path,
) -> Option<&'a Plan> {
    let (repo, relative, path) = worktree_at(workspace, dir)?;
    let branch = git::current_branch(&path).ok().flatten();
    plans::claiming_plan(plans, &repo, &relative, branch.as_deref())
}

/// The worktree `dir` is in: its repo, its path in the workspace
/// (`worktrees/<repo>/<slug>`), and its directory.
pub fn worktree_at(workspace: &Workspace, dir: &Path) -> Option<(String, String, PathBuf)> {
    let dir = dir.canonicalize().ok()?;
    let worktrees = workspace.worktrees_dir().canonicalize().ok()?;
    let mut parts = dir.strip_prefix(&worktrees).ok()?.components();
    let repo = parts.next()?.as_os_str().to_str()?.to_owned();
    let slug = parts.next()?.as_os_str().to_str()?.to_owned();
    let path = worktrees.join(&repo).join(&slug);
    path.join(".git")
        .exists()
        .then(|| (repo.clone(), format!("worktrees/{repo}/{slug}"), path))
}

/// The worktree under `worktrees/` that `dir` is in, if any.
pub fn current_worktree<'a>(workspace: &Workspace, rows: &'a [Row], dir: &Path) -> Option<&'a Row> {
    let dir = dir.canonicalize().ok()?;
    let worktrees = workspace.worktrees_dir().canonicalize().ok()?;
    if !dir.starts_with(&worktrees) {
        return None;
    }
    rows.iter()
        .filter(|row| !row.main_clone && !row.missing)
        .filter_map(|row| {
            let path = workspace.root.join(&row.path).canonicalize().ok()?;
            (path.starts_with(&worktrees) && dir.starts_with(&path))
                .then_some((path.as_os_str().len(), row))
        })
        // Nested worktrees: the innermost one.
        .max_by_key(|(len, _)| *len)
        .map(|(_, row)| row)
}

/// Commits in the worktree at `path` (of `repo`) that the plan's progress log doesn't
/// cover. With a `logged` record from the plan's last entry (`wb plan note` and
/// `wb plan done` make one): commits since the HEAD it recorded. Otherwise, for logs
/// written by hand: commits since the default branch dated after the last entry. Those
/// dates are days, so a commit on the day of the last entry counts as logged.
pub fn unlogged_commits(
    workspace: &Workspace,
    plan: &Plan,
    repo: &str,
    path: &Path,
    default_branch: &str,
) -> usize {
    let last = plan.log.last().map(|entry| entry.date.as_str());
    // A record is "<head> <date> <entries> <plan file>": it holds while the log is as it
    // was then, with the same last date and number of entries. A new entry, even one
    // written by hand the same day, outdates it. (Records from before the count was kept
    // have three fields, and are checked by date alone.)
    if let Some(record) = records::get(workspace, repo, records::LOGGED, path) {
        let (head, date, entries, file) = parse_logged(&record);
        if !head.is_empty()
            && Some(date) == last
            && entries.is_none_or(|entries| entries == plan.log.len())
            && file == plan.file_name
            && git::is_ancestor(path, head, "HEAD")
        {
            return git::count_commits(path, &format!("{head}..HEAD")).unwrap_or(0);
        }
    }
    git::commit_dates(
        path,
        &format!("{}..HEAD", git::base_ref(path, default_branch)),
    )
    .unwrap_or_default()
    .iter()
    .filter(|date| last.is_none_or(|last| date.as_str() > last))
    .count()
}

/// A `logged` record's fields: HEAD, date, number of entries (if recorded), plan file.
fn parse_logged(record: &str) -> (&str, &str, Option<usize>, &str) {
    let fields: Vec<&str> = record.splitn(4, ' ').collect();
    match fields.as_slice() {
        [head, date, entries, file] if entries.parse::<usize>().is_ok() => {
            (head, date, entries.parse().ok(), file)
        }
        [head, date, _, ..] => {
            let file = record.splitn(3, ' ').nth(2).unwrap_or_default();
            (head, date, None, file)
        }
        _ => ("", "", None, ""),
    }
}

/// Records each worktree's HEAD as logged by the plan's entry dated `date`, after a
/// `wb plan note` or `wb plan done`. Best effort: without the record, the date rule
/// applies.
pub fn record_logged(workspace: &Workspace, plan_file: &str, date: &str) {
    let Ok(plans) = plans::load_all(&workspace.root) else {
        return;
    };
    let Some(entries) = plans
        .iter()
        .find(|plan| plan.file_name == plan_file)
        .map(|plan| plan.log.len())
    else {
        return;
    };
    for repo in workspace.cloned_repos().unwrap_or_default() {
        let Ok(worktrees) = git::worktrees(&workspace.repo_dir(&repo)) else {
            continue;
        };
        for worktree in worktrees.into_iter().skip(1) {
            let relative = workspace.relative(&worktree.path);
            let claimant =
                plans::claiming_plan(&plans, &repo, &relative, worktree.branch.as_deref());
            if claimant.is_none_or(|plan| plan.file_name != plan_file) {
                continue;
            }
            if let Ok(head) = git::head(&worktree.path) {
                let value = format!("{} {date} {entries} {plan_file}", head.trim());
                let _ = records::set(workspace, &repo, records::LOGGED, &worktree.path, &value);
            }
        }
    }
}

/// Records the HEAD of one worktree `plan` just claimed as logged by its latest entry:
/// its commits so far predate the claim. Only this worktree: the plan's others may
/// have commits still to log.
pub fn record_claimed(workspace: &Workspace, plan: &Plan, repo: &str, path: &Path) {
    let Some(last) = plan.log.last() else {
        return;
    };
    if let Ok(head) = git::head(path) {
        let value = format!(
            "{} {} {} {}",
            head.trim(),
            last.date,
            plan.log.len(),
            plan.file_name
        );
        let _ = records::set(workspace, repo, records::LOGGED, path, &value);
    }
}

/// A hash of a plan file's contents, to tell its states apart in records; `None` for a
/// name that isn't plain (records can't hold it) or a file it can't read.
pub fn plan_file_hash(workspace: &Workspace, file_name: &str) -> Option<String> {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};

    if !plans::is_plain_name(file_name) {
        return None;
    }
    let relative = format!("{}/{file_name}", plans::PLANS_DIR);
    crate::workspace::reject_symlinks(&workspace.root, Path::new(&relative)).ok()?;
    let text = std::fs::read(workspace.root.join(&relative)).ok()?;
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    Some(format!("{:016x}", hasher.finish()))
}

/// After a `wb plan` command edited a plan from inside a worktree: records what it wrote
/// for that worktree, so the Stop hook reminds that session (and only it) to commit it.
pub fn record_written(workspace: &Workspace, file_name: &str) {
    let Ok(dir) = std::env::current_dir() else {
        return;
    };
    let (Some((repo, _, path)), Some(hash)) = (
        worktree_at(workspace, &dir),
        plan_file_hash(workspace, file_name),
    ) else {
        return;
    };
    let _ = records::set_entry(workspace, &repo, records::WRITTEN, &path, file_name, &hash);
}

/// Main clones with changes to tracked files, which AGENTS.md rules out: `wb sync` only
/// fast-forwards a clean clone, and new worktrees start from it. Untracked files (`.env`)
/// belong there and don't count.
pub fn main_clone_edits(workspace: &Workspace, rows: &[Row]) -> Vec<String> {
    rows.iter()
        .filter(|row| row.main_clone && !row.missing)
        .filter_map(|row| {
            let changes =
                git::change_count(&workspace.root.join(&row.path), git::Untracked::Exclude).ok()?;
            (changes > 0).then(|| {
                format!(
                    "{}: {} to tracked files in the main clone; move them to a \
                     worktree (`git stash` there, `git stash pop` in the worktree), so `wb sync` \
                     can keep it current",
                    row.path,
                    ui::count(changes, "change", "changes")
                )
            })
        })
        .collect()
}

/// Plans' worktrees that aren't checked out on this machine, with how to recreate them.
pub fn elsewhere(views: &[PlanView<'_>]) -> Vec<String> {
    views
        .iter()
        .filter_map(|view| {
            let worktrees: Vec<&str> = view
                .drift
                .iter()
                .filter(|drift| drift.is_elsewhere())
                .filter_map(|drift| match drift {
                    Drift::MissingWorktree { worktree, .. } => Some(worktree.as_str()),
                    _ => None,
                })
                .collect();
            // One line per plan: one command recreates all its worktrees.
            match worktrees.as_slice() {
                [] => None,
                [_] => view
                    .drift
                    .iter()
                    .find(|drift| drift.is_elsewhere())
                    .map(|drift| drift.describe(view.plan)),
                many => Some(format!(
                    "notes/plans/{} names {}, which aren't checked out here; `wb worktree new \
                     --plan {}` recreates them",
                    view.plan.file_name,
                    many.join(", "),
                    plans::command_name(view.plan)
                )),
            }
        })
        .collect()
}

/// Every drift message for `views`, then one for each worktree no plan claims.
pub fn findings(views: &[PlanView<'_>], unclaimed: &[&Row]) -> Vec<String> {
    views
        .iter()
        .flat_map(|view| {
            view.drift
                .iter()
                .filter(|drift| !drift.is_elsewhere())
                .map(|drift| drift.describe(view.plan))
        })
        .chain(unclaimed.iter().map(|row| describe_unclaimed(row)))
        .collect()
}

/// One plan with the worktrees it claims.
#[derive(Debug)]
pub struct PlanView<'a> {
    pub plan: &'a Plan,
    pub state: State,
    pub last_activity: Option<String>,
    pub rows: Vec<&'a Row>,
    pub drift: Vec<Drift>,
}

/// Groups the worktree rows by the plan that claims them. Returns every open plan, plus
/// closed ones that still have worktrees or drift, most urgent first; and the worktrees
/// under `worktrees/` that no plan claims.
pub fn by_plan<'a>(
    workspace: &Workspace,
    plans: &'a [Plan],
    all_rows: &'a [Row],
    idle_days: u32,
) -> (Vec<PlanView<'a>>, Vec<&'a Row>) {
    let today = plans::today();
    let mut claimed: HashMap<&str, Vec<&Row>> = HashMap::new();
    let mut unclaimed = Vec::new();
    for row in all_rows.iter().filter(|row| !row.main_clone) {
        match plans::claiming_plan(plans, &row.repo, &row.path, row.branch.as_deref()) {
            Some(plan) => claimed.entry(&plan.file_name).or_default().push(row),
            None if row.path.starts_with("worktrees/") => unclaimed.push(row),
            None => {}
        }
    }
    let unsaved: Vec<String> = git::changed_paths(&workspace.root, plans::PLANS_DIR)
        .into_iter()
        .filter_map(|path| {
            path.strip_prefix(&format!("{}/", plans::PLANS_DIR))
                .map(str::to_owned)
        })
        .collect();
    let mut defaults = HashMap::new();
    let mut views: Vec<PlanView<'a>> = plans
        .iter()
        .filter_map(|plan| {
            let rows = claimed.remove(plan.file_name.as_str()).unwrap_or_default();
            let (activity, mut drift) = examine(workspace, plan, &rows, all_rows, &mut defaults);
            if unsaved.contains(&plan.file_name) {
                drift.push(Drift::UnsavedEdits);
            }
            if !plan.is_open() && rows.is_empty() && drift.is_empty() {
                return None;
            }
            Some(PlanView {
                plan,
                state: state(plan, &activity, &today, idle_days),
                last_activity: last_activity(plan, &activity),
                rows,
                drift,
            })
        })
        .collect();
    // Stable: plans in the same state stay in file-name order.
    views.sort_by_key(|view| view.state);
    (views, unclaimed)
}

/// The activity and drift of one plan's worktrees.
fn examine(
    workspace: &Workspace,
    plan: &Plan,
    rows: &[&Row],
    all_rows: &[Row],
    defaults: &mut HashMap<String, Option<String>>,
) -> (Activity, Vec<Drift>) {
    let mut activity = Activity::default();
    let mut drift = Vec::new();
    for row in rows {
        if row.missing {
            if plan.is_open() {
                // Deleted on this machine; recreatable if the plan records it and its branch
                // is still around.
                let recreatable = plan.meta.repos.iter().flatten().any(|entry| {
                    entry.worktree.as_deref().map(|w| w.trim_end_matches('/'))
                        == Some(row.path.as_str())
                        && recreatable(workspace, entry).is_ok()
                });
                drift.push(Drift::MissingWorktree {
                    worktree: row.path.clone(),
                    recreatable,
                    registered: true,
                });
            }
            continue;
        }
        activity.open_pull_request |= row.has_open_pull_request();
        let path = workspace.root.join(&row.path);
        if plan.is_open() {
            if let Some(pr) = row.pull_request.as_deref()
                && pr.split_whitespace().nth(1) == Some("MERGED")
            {
                drift.push(Drift::MergedButOpen {
                    worktree: row.path.clone(),
                    pull_request: pr.split_whitespace().next().unwrap_or(pr).to_owned(),
                });
            }
        // With no remote, every commit is "unpushed": the repo's own warning covers it.
        } else if git::has_remote(&path)
            && let Ok(commits) = git::unpushed_commits(&path)
            && commits > 0
        {
            drift.push(Drift::UnpushedWork {
                worktree: row.path.clone(),
                commits,
            });
        }
        let default = defaults
            .entry(row.repo.clone())
            .or_insert_with(|| git::default_branch(&workspace.repo_dir(&row.repo)).ok());
        let Some(default) = default else {
            continue;
        };
        // Merged without a pull request lookup (offline, or no gh) still shows.
        if plan.is_open()
            && !drift.iter().any(
                |d| matches!(d, Drift::MergedButOpen { worktree, .. } if *worktree == row.path),
            )
            && let Some(branch) = row.branch.as_deref()
            && git::merged_into(&path, branch, default)
        {
            drift.push(Drift::MergedBranch {
                worktree: row.path.clone(),
                into: default.clone(),
            });
        }
        let dates = git::commit_dates(&path, &format!("{}..HEAD", git::base_ref(&path, default)))
            .unwrap_or_default();
        if plan.is_open() {
            let unlogged = unlogged_commits(workspace, plan, &row.repo, &path, default);
            if unlogged > 0 {
                drift.push(Drift::UnloggedCommits {
                    worktree: row.path.clone(),
                    commits: unlogged,
                });
            }
        }
        if let Some(newest) = dates.into_iter().max() {
            activity.last_commit = activity.last_commit.max(Some(newest));
        }
    }
    if plan.is_open() {
        for entry in plan.meta.repos.iter().flatten() {
            let Some(worktree) = entry.worktree.as_deref().map(|w| w.trim_end_matches('/')) else {
                continue;
            };
            // The template's placeholder, or a worktree git knows (even if another plan
            // claims it, or its directory is gone: the rows above report that).
            if worktree.is_empty()
                || worktree.contains('<')
                || all_rows.iter().any(|row| row.path == worktree)
            {
                continue;
            }
            // Not here, but its branch is merged (its worktree cleaned away after the
            // merge, say): the plan is what's out of date.
            if let Some(into) = merged_on_origin(workspace, entry) {
                drift.push(Drift::MergedBranch {
                    worktree: worktree.to_owned(),
                    into,
                });
                continue;
            }
            // The plan is right; `wb doctor` says the repo isn't out yet.
            if unpublished(workspace, entry) {
                continue;
            }
            drift.push(Drift::MissingWorktree {
                worktree: worktree.to_owned(),
                recreatable: recreatable(workspace, entry).is_ok(),
                registered: false,
            });
        }
    }
    (activity, drift)
}

/// The default branch a plan entry's branch is merged into: every commit of it is in
/// `origin/<default>` (a fast-forward merge leaves the two equal). Looks at the local
/// branch, else the remote one, as of the last fetch. Only for a worktree that isn't
/// here, where there's no worktree left to ask whether the branch ever moved.
fn merged_on_origin(workspace: &Workspace, entry: &plans::PlanRepo) -> Option<String> {
    let (repo, branch) = (entry.repo.as_deref()?, entry.branch.as_deref()?);
    if crate::commands::vars::validate_name("repo", repo).is_err() || branch.contains('<') {
        return None;
    }
    let main = workspace.repo_dir(repo);
    if !main.join(".git").exists() {
        return None;
    }
    let default = git::default_branch(&main).ok()?;
    let target = format!("refs/remotes/origin/{default}");
    let tip = [
        format!("refs/heads/{branch}"),
        format!("refs/remotes/origin/{branch}"),
    ]
    .into_iter()
    .find(|reference| git::ref_exists(&main, reference))?;
    (branch != default && git::is_ancestor(&main, &tip, &target)).then_some(default)
}

/// Whether a plan's worktree is in a repo started with `wb repo new` on another machine
/// and not published yet: listed with no URL, and not cloned here.
fn unpublished(workspace: &Workspace, entry: &plans::PlanRepo) -> bool {
    entry.repo.as_deref().is_some_and(|repo| {
        workspace
            .manifest
            .repo(repo)
            .is_some_and(|listed| listed.url.is_empty())
            && !workspace.repo_dir(repo).join(".git").exists()
    })
}

/// A recorded worktree that `wb worktree new --plan` can recreate on this machine.
pub struct Recreatable {
    pub repo: String,
    pub branch: String,
    pub worktree: String,
}

/// Whether a plan's `repos:` entry can be recreated here: a plain recorded path
/// (`worktrees/<repo>/<name>`) that doesn't exist, in a cloned repo that has the branch,
/// locally or on origin. Otherwise why not, or `None` for an entry that isn't a worktree
/// at all (the template's placeholder). Plan contents are untrusted, so names and paths
/// are checked first. Drift and `wb worktree new --plan` share this, so they agree.
pub fn recreatable(
    workspace: &Workspace,
    entry: &plans::PlanRepo,
) -> Result<Recreatable, Option<String>> {
    let (Some(repo), Some(branch), Some(worktree)) = (
        entry.repo.as_deref(),
        entry.branch.as_deref(),
        entry.worktree.as_deref().map(|w| w.trim_end_matches('/')),
    ) else {
        return Err(None);
    };
    if repo.contains('<') || branch.contains('<') || worktree.contains('<') {
        return Err(None);
    }
    crate::commands::vars::validate_name("repo", repo).map_err(|err| Some(format!("{err:#}")))?;
    let parts: Vec<&str> = worktree.split('/').collect();
    let recorded_path = matches!(
        parts.as_slice(),
        ["worktrees", in_repo, slug]
            if *in_repo == repo && crate::commands::vars::validate_name("worktree", slug).is_ok()
    );
    if !recorded_path {
        return Err(Some(format!(
            "a recorded worktree should be worktrees/{repo}/<name>"
        )));
    }
    if crate::workspace::reject_symlinks(&workspace.root, Path::new(worktree)).is_err() {
        return Err(Some(
            "it's inside a symlink, which workbay doesn't follow".to_owned(),
        ));
    }
    if workspace.root.join(worktree).exists() {
        return Err(Some("it's already here".to_owned()));
    }
    let main = workspace.repo_dir(repo);
    if !main.join(".git").exists() {
        if workspace
            .manifest
            .repo(repo)
            .is_some_and(|listed| listed.url.is_empty())
        {
            return Err(Some(format!(
                "{repo} isn't published yet (started with `wb repo new` on another machine)"
            )));
        }
        return Err(Some(format!(
            "repos/{repo} isn't cloned; run `wb sync` first"
        )));
    }
    let available = git::ref_exists(&main, &format!("refs/heads/{branch}"))
        || git::ref_exists(&main, &format!("refs/remotes/origin/{branch}"));
    if !available {
        return Err(Some(format!("branch {branch} isn't here or on origin")));
    }
    Ok(Recreatable {
        repo: repo.to_owned(),
        branch: branch.to_owned(),
        worktree: worktree.to_owned(),
    })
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
