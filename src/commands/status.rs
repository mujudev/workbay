//! `wb status`: every clone and worktree, with branch, changes, ahead/behind, pull
//! request, and the plan that owns it. git and gh calls run in parallel.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use anyhow::Result;
use serde::Serialize;

use crate::cli::StatusArgs;
use crate::config::Config;
use crate::git::Worktree;
use crate::plan_state::PlanView;
use crate::plans::Plan;
use crate::workspace::Workspace;
use crate::{git, github, json, parallel, plan_state, plans, ui};

/// One clone or worktree.
#[derive(Clone, Debug, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one checkout, each a field of `wb status --json`"
)]
pub struct Row {
    pub repo: String,
    pub branch: Option<String>,
    pub path: String,
    pub main_clone: bool,
    /// The worktree directory is gone (git still lists it until `git worktree prune`).
    pub missing: bool,
    pub changes: usize,
    pub behind: Option<u32>,
    pub ahead: Option<u32>,
    /// With no upstream configured: commits on no remote at all.
    pub unpushed: Option<usize>,
    /// An upstream is configured but git can't compare against it: deleted on the remote
    /// (after a merge, often), or never fetched.
    pub upstream_gone: bool,
    /// The repo has no remote (`wb repo new`): its commits exist only on this machine.
    pub local_only: bool,
    pub pull_request: Option<String>,
    /// The claiming plan as "file (status)", for the table.
    pub plan: Option<String>,
    /// The claiming plan's file name and status, for scripts.
    pub plan_file: Option<String>,
    pub plan_status: Option<String>,
}

impl Row {
    /// Whether the row's branch has an open pull request (only known online).
    pub fn has_open_pull_request(&self) -> bool {
        self.pull_request
            .as_deref()
            .is_some_and(|pr| pr.split_whitespace().nth(1) == Some("OPEN"))
    }
}

/// Whether to look up pull requests on GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Online,
    Offline,
}

pub fn run(args: &StatusArgs) -> Result<()> {
    let workspace = Workspace::discover()?;
    let network = if args.offline {
        Network::Offline
    } else {
        Network::Online
    };
    let mut rows = collect(&workspace, network)?;
    let gh_logged_out = !args.offline && github::is_available() && failed_for_login(&rows);
    if gh_logged_out && !args.json {
        // Every lookup failed because gh isn't logged in: as good as offline, said once.
        for row in &mut rows {
            if row.pull_request.as_deref() == Some("?") {
                row.pull_request = None;
            }
        }
    }
    if args.by_plan {
        return by_plan(&workspace, &rows, args.json);
    }
    if args.json {
        json::print_list("worktrees", &rows)?;
    } else if rows.is_empty() {
        ui::note("no repos cloned yet (try `wb repo add <url>` or `wb sync`)");
    } else {
        anstream::print!("{}", table(&rows));
        explain_pull_requests(&rows, args.offline, gh_logged_out);
    }
    Ok(())
}

#[derive(Serialize)]
struct PlanJson<'a> {
    path: String,
    title: &'a str,
    status: &'a str,
    state: plan_state::State,
    owner: Option<&'a str>,
    waiting_on: Option<&'a str>,
    updated: Option<&'a str>,
    last_activity: Option<&'a str>,
    worktrees: &'a [&'a Row],
    drift: &'a [plan_state::Drift],
}

#[derive(Serialize)]
struct ByPlanJson<'a> {
    plans: Vec<PlanJson<'a>>,
    unclaimed: &'a [&'a Row],
    /// Main clones with changes to tracked files, as drift messages.
    main_clone_edits: Vec<String>,
}

fn by_plan(workspace: &Workspace, rows: &[Row], as_json: bool) -> Result<()> {
    let plans = plans::load_all(&workspace.root)?;
    let idle_days = Config::load()?.plans.idle_days;
    let (views, unclaimed) = plan_state::by_plan(workspace, &plans, rows, idle_days);
    if as_json {
        let plans = views
            .iter()
            .map(|view| PlanJson {
                path: format!("notes/plans/{}", view.plan.file_name),
                title: &view.plan.title,
                status: view.plan.status(),
                state: view.state,
                owner: view.plan.meta.owner.as_deref(),
                waiting_on: view.plan.meta.waiting_on.as_deref(),
                updated: view.plan.meta.updated.as_deref(),
                last_activity: view.last_activity.as_deref(),
                worktrees: &view.rows,
                drift: &view.drift,
            })
            .collect();
        return json::print(&ByPlanJson {
            plans,
            unclaimed: &unclaimed,
            main_clone_edits: plan_state::main_clone_edits(workspace, rows),
        });
    }
    if views.is_empty() {
        ui::note("no open plans (start one with `wb plan new \"<title>\"`)");
    } else {
        anstream::print!("{}", plan_table(&views));
    }
    let mut findings = plan_state::findings(&views, &[]);
    findings.extend(plan_state::main_clone_edits(workspace, rows));
    if !findings.is_empty() {
        println!("\nDrift (plans that don't match git):");
        for finding in findings {
            println!("- {finding}");
        }
    }
    if !unclaimed.is_empty() {
        let rows: Vec<Row> = unclaimed.into_iter().cloned().collect();
        let mut text = String::from("\nWorktrees no plan claims:\n");
        for line in table(&rows).lines() {
            let _ = writeln!(text, "  {line}");
        }
        // Through anstream, which drops the table's styling when stdout isn't a terminal.
        anstream::print!("{text}");
    }
    Ok(())
}

fn plan_table(views: &[PlanView<'_>]) -> String {
    let dash = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("-")
            .to_owned()
    };
    let cells: Vec<Vec<String>> = views
        .iter()
        .map(|view| {
            let worktrees: Vec<String> = view
                .rows
                .iter()
                .map(|row| {
                    // What the worktree still needs, so the plan's table shows it.
                    let mut notes = Vec::new();
                    if let Some(pr) = row
                        .pull_request
                        .as_deref()
                        .filter(|pr| !matches!(*pr, "-" | "?"))
                    {
                        notes.push(pr.to_owned());
                    }
                    if row.local_only {
                        notes.push("local only".to_owned());
                    } else if row.behind.is_none() && !row.upstream_gone && !row.missing {
                        notes.push(match row.unpushed {
                            Some(n) if n > 0 => format!("no upstream, {n} unpushed"),
                            _ => "no upstream".to_owned(),
                        });
                    }
                    if notes.is_empty() {
                        row.path.clone()
                    } else {
                        format!("{} ({})", row.path, notes.join("; "))
                    }
                })
                .collect();
            vec![
                view.state.label().to_owned(),
                view.plan.file_name.clone(),
                dash(view.plan.meta.owner.as_deref()),
                dash(view.last_activity.as_deref()),
                if worktrees.is_empty() {
                    "-".to_owned()
                } else {
                    worktrees.join(", ")
                },
                view.plan.title.clone(),
            ]
        })
        .collect();
    ui::table(
        &[
            "STATE",
            "PLAN",
            "OWNER",
            "LAST ACTIVE",
            "WORKTREES",
            "TITLE",
        ],
        &cells,
    )
}

/// Why the PR column says what it does, when it isn't the usual: `?` (the lookup failed)
/// or `-` everywhere because nothing was looked up.
/// Whether PR lookups failed because gh isn't logged in: some lookup failed, and gh says
/// it isn't (asked only then, since a bad login on any host makes it say so).
fn failed_for_login(rows: &[Row]) -> bool {
    rows.iter()
        .any(|row| row.pull_request.as_deref() == Some("?"))
        && !github::is_authenticated()
}

fn explain_pull_requests(rows: &[Row], offline: bool, gh_logged_out: bool) {
    let worktrees = rows.iter().filter(|row| !row.main_clone && !row.missing);
    if offline || worktrees.clone().next().is_none() {
        return;
    }
    if !github::is_available() {
        ui::note("PRs weren't looked up: gh isn't installed (https://cli.github.com)");
    } else if gh_logged_out {
        ui::note("PRs weren't looked up: gh isn't logged in (`gh auth login`)");
    } else if worktrees
        .clone()
        .any(|row| row.pull_request.as_deref() == Some("?"))
    {
        ui::note(
            "PR `?`: the lookup failed; is gh logged in (`gh auth status`)? `--offline` skips \
             the lookups",
        );
    }
}

/// Status rows for every clone and worktree, repos sorted by name, main clone first.
pub fn collect(workspace: &Workspace, network: Network) -> Result<Vec<Row>> {
    let network = if network == Network::Online && !github::is_available() {
        Network::Offline
    } else {
        network
    };
    let plans = plans::load_all(&workspace.root)?;
    let repos = workspace.cloned_repos()?;
    let lists = parallel::map(&repos, parallel::MAX_JOBS, |repo| {
        git::worktrees(&workspace.repo_dir(repo))
    });

    let mut targets: Vec<(String, Worktree, bool)> = Vec::new();
    for (repo, list) in repos.iter().zip(lists) {
        for (index, worktree) in list?.into_iter().enumerate() {
            targets.push((repo.clone(), worktree, index == 0));
        }
    }
    let mut rows = parallel::map(
        &targets,
        parallel::MAX_JOBS,
        |(repo, worktree, main_clone)| row(workspace, &plans, repo, worktree, *main_clone),
    );
    if network == Network::Online {
        add_pull_requests(workspace, &mut rows);
    }
    Ok(rows)
}

fn row(
    workspace: &Workspace,
    plans: &[Plan],
    repo: &str,
    worktree: &Worktree,
    main_clone: bool,
) -> Row {
    let path = workspace.relative(&worktree.path);
    let branch = worktree.branch.clone();
    let claimant = if main_clone {
        None
    } else {
        plans::claiming_plan(plans, repo, &path, branch.as_deref())
    };
    let plan = claimant.map(|plan| format!("{} ({})", plan.file_name, plan.status()));
    let plan_file = claimant.map(|plan| plan.file_name.clone());
    let plan_status = claimant.map(|plan| plan.status().to_owned());
    let mut row = Row {
        repo: repo.to_owned(),
        branch,
        path,
        main_clone,
        missing: !worktree.path.is_dir(),
        changes: 0,
        behind: None,
        ahead: None,
        unpushed: None,
        upstream_gone: false,
        local_only: false,
        pull_request: None,
        plan,
        plan_file,
        plan_status,
    };
    if row.missing {
        return row;
    }
    let summary = git::summary(&worktree.path).unwrap_or_default();
    row.changes = summary.changes;
    row.local_only = !git::has_remote(&worktree.path);
    if let Some((behind, ahead)) = summary.behind_ahead {
        row.behind = Some(behind);
        row.ahead = Some(ahead);
    } else if summary.has_upstream {
        row.upstream_gone = true;
    } else if !row.main_clone {
        row.unpushed = git::unpushed_commits(&worktree.path).ok();
    }
    row
}

/// Fills in the PR column with one gh call per repo, run in parallel.
fn add_pull_requests(workspace: &Workspace, rows: &mut [Row]) {
    let wants_pr = |row: &Row| !row.main_clone && !row.missing;
    let mut branches: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in rows.iter().filter(|row| wants_pr(row)) {
        if let Some(branch) = &row.branch {
            branches
                .entry(row.repo.clone())
                .or_default()
                .push(branch.clone());
        }
    }
    let queries: Vec<(String, Vec<String>)> = branches.into_iter().collect();
    let answers = parallel::map(&queries, parallel::MAX_JOBS, |(repo, branches)| {
        github::pull_requests(&workspace.repo_dir(repo), branches)
    });
    let mut found: HashMap<(&str, &str), String> = HashMap::new();
    for ((repo, branches), answer) in queries.iter().zip(answers) {
        for (i, branch) in branches.iter().enumerate() {
            let pr = match &answer {
                None => "?".to_owned(),
                Some(prs) => prs[i]
                    .as_ref()
                    .map_or_else(|| "-".to_owned(), github::PullRequest::label),
            };
            found.insert((repo, branch), pr);
        }
    }
    for row in rows.iter_mut().filter(|row| wants_pr(row)) {
        row.pull_request = Some(match &row.branch {
            Some(branch) => found
                .get(&(row.repo.as_str(), branch.as_str()))
                .cloned()
                .unwrap_or_else(|| "?".to_owned()),
            None => "-".to_owned(),
        });
    }
}

pub fn table(rows: &[Row]) -> String {
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            vec![
                row.repo.clone(),
                row.branch
                    .clone()
                    .unwrap_or_else(|| "(detached)".to_owned()),
                row.path.clone(),
                if row.missing {
                    "missing".to_owned()
                } else {
                    row.changes.to_string()
                },
                match (row.behind, row.ahead) {
                    (Some(behind), Some(ahead)) => format!("-{behind} +{ahead}"),
                    _ if row.local_only => "local only (no remote)".to_owned(),
                    _ if row.upstream_gone => "upstream gone".to_owned(),
                    _ => match row.unpushed {
                        Some(unpushed) if unpushed > 0 => {
                            format!("no upstream, {unpushed} unpushed")
                        }
                        _ => "no upstream".to_owned(),
                    },
                },
                if row.main_clone {
                    "(main clone)".to_owned()
                } else {
                    row.pull_request.clone().unwrap_or_else(|| "-".to_owned())
                },
                row.plan.clone().unwrap_or_else(|| "-".to_owned()),
            ]
        })
        .collect();
    ui::table(
        &[
            "REPO",
            "BRANCH",
            "PATH",
            "CHANGES",
            "BEHIND/AHEAD",
            "PR",
            "PLAN",
        ],
        &cells,
    )
}
