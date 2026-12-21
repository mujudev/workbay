//! `wb status`: every clone and worktree, with branch, changes, ahead/behind, pull
//! request, and the plan that owns it. git and gh calls run in parallel.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use serde::Serialize;

use crate::cli::StatusArgs;
use crate::git::Worktree;
use crate::plans::Plan;
use crate::workspace::Workspace;
use crate::{git, github, parallel, plans, ui};

/// One clone or worktree.
#[derive(Clone, Debug, Serialize)]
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
    pub pull_request: Option<String>,
    pub plan: Option<String>,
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
    let rows = collect(&workspace, network)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else if rows.is_empty() {
        ui::note("no repos cloned yet (try `wb repo add <url>` or `wb sync`)");
    } else {
        anstream::print!("{}", table(&rows));
    }
    Ok(())
}

/// Status rows for every clone and worktree, repos sorted by name, main clone first.
pub fn collect(workspace: &Workspace, network: Network) -> Result<Vec<Row>> {
    let network = if network == Network::Online && !github::is_available() {
        Network::Offline
    } else {
        network
    };
    let plans = plans::load_all(&workspace.plans_dir())?;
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
    let plan = if main_clone {
        None
    } else {
        plans::owner(plans, &path, branch.as_deref())
    };
    let mut row = Row {
        repo: repo.to_owned(),
        branch,
        path,
        main_clone,
        missing: !worktree.path.is_dir(),
        changes: 0,
        behind: None,
        ahead: None,
        pull_request: None,
        plan,
    };
    if row.missing {
        return row;
    }
    let summary = git::summary(&worktree.path).unwrap_or_default();
    row.changes = summary.changes;
    if let Some((behind, ahead)) = summary.behind_ahead {
        row.behind = Some(behind);
        row.ahead = Some(ahead);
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
                    _ => "no upstream".to_owned(),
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
