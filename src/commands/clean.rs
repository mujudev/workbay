//! `wb clean`: removes worktrees whose work is finished. A worktree is finished when its
//! owning plan is done or abandoned, its pull request is merged, or its pushed branch is
//! already in the default branch. Removal never loses work: it refuses as
//! `wb worktree rm` does.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::cli::CleanArgs;
use crate::commands::worktree::{self, Safety};
use crate::config::Config;
use crate::git::Worktree;
use crate::github::PullRequest;
use crate::plans::Plan;
use crate::workspace::Workspace;
use crate::{git, github, hooks, plans, ui};

struct Candidate {
    repo: String,
    main: PathBuf,
    path: PathBuf,
    relative: String,
    reasons: Vec<String>,
    safety: Safety,
    plan: Option<Plan>,
    default_branch: Option<String>,
}

pub fn run(args: &CleanArgs) -> Result<()> {
    let workspace = Workspace::discover()?;
    let config = Config::load()?;
    let plans = plans::load_all(&workspace.plans_dir())?;
    let online = !args.offline && github::is_available();
    let candidates = find_candidates(&workspace, &plans, online)?;

    if candidates.is_empty() {
        ui::note("nothing to clean: no worktree has a done plan or a merged branch");
        return Ok(());
    }
    let mut removed = Vec::new();
    for candidate in &candidates {
        let reasons = candidate.reasons.join("; ");
        warn_unlogged(candidate);
        if args.dry_run {
            ui::note(format_args!(
                "would remove {} ({reasons})",
                candidate.relative
            ));
            println!("{}", candidate.relative);
            continue;
        }
        ui::note(format_args!("{} ({reasons})", candidate.relative));
        match worktree::remove_checked(
            &workspace,
            &candidate.repo,
            &candidate.main,
            &candidate.path,
            candidate.safety,
        ) {
            Ok(()) => {
                println!("{}", candidate.relative);
                removed.push(candidate.relative.clone());
            }
            Err(err) => {
                ui::warn(format_args!("kept {}: {err:#}", candidate.relative));
                let name = candidate
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui::note(format_args!(
                    "if you're sure, `wb worktree rm {} {name} --force` removes it anyway",
                    candidate.repo
                ));
            }
        }
    }
    if !removed.is_empty() {
        ui::note(format_args!("removed {} worktree(s)", removed.len()));
        hooks::run(
            "post_clean",
            &config.hooks.post_clean,
            &workspace.root,
            &[
                ("WORKBAY_ROOT", workspace.root.display().to_string()),
                ("WORKBAY_NAME", workspace.name().to_owned()),
                ("WORKBAY_REMOVED", removed.join("\n")),
            ],
        );
    }
    Ok(())
}

/// Every worktree that's finished, with why.
fn find_candidates(workspace: &Workspace, plans: &[Plan], online: bool) -> Result<Vec<Candidate>> {
    let mut candidates = Vec::new();
    for repo in workspace.cloned_repos()? {
        let main = workspace.repo_dir(&repo);
        let worktrees: Vec<Worktree> = match git::worktrees(&main) {
            Ok(list) => list
                .into_iter()
                .skip(1)
                .filter(|w| w.path.is_dir())
                .collect(),
            Err(err) => {
                ui::warn(format_args!("skipped {repo}: {err:#}"));
                continue;
            }
        };
        let default_branch = git::default_branch(&main).ok();
        let prs = if online {
            let branches: Vec<String> = worktrees.iter().filter_map(|w| w.branch.clone()).collect();
            github::pull_requests(&main, &branches)
        } else {
            None
        };
        let mut with_branch = 0;
        for worktree in worktrees {
            let pr = worktree.branch.as_ref().and_then(|_| {
                let pr = prs
                    .as_ref()
                    .and_then(|prs| prs.get(with_branch).cloned().flatten());
                with_branch += 1;
                pr
            });
            if let Some(candidate) = judge(
                workspace,
                plans,
                &repo,
                &main,
                &worktree,
                pr.as_ref(),
                default_branch.as_deref(),
            ) {
                candidates.push(candidate);
            }
        }
    }
    Ok(candidates)
}

/// Why `worktree` is finished, if it is.
fn judge(
    workspace: &Workspace,
    plans: &[Plan],
    repo: &str,
    main: &Path,
    worktree: &Worktree,
    pr: Option<&PullRequest>,
    default_branch: Option<&str>,
) -> Option<Candidate> {
    let relative = workspace.relative(&worktree.path);
    let plan = plans::owning_plan(plans, &relative, worktree.branch.as_deref());
    let mut reasons = Vec::new();
    let mut safety = Safety::KeepWork;
    if let Some(plan) = plan
        && !plan.is_open()
    {
        reasons.push(format!(
            "plan {} is {}",
            plan.file_name.trim_end_matches(".md"),
            plan.status()
        ));
    }
    if let Some(pr) = pr.filter(|pr| pr.state == "MERGED") {
        reasons.push(format!("pull request {} is merged", pr.number));
        // After a squash merge the branch's commits aren't on any remote, but they're
        // safe if the merged pull request's head is exactly this worktree's HEAD.
        if pr.head.is_some() && pr.head.as_deref() == git::head(&worktree.path).ok().as_deref() {
            safety = Safety::KeepChanges;
        }
    } else if let Some(default) = default_branch
        && let Some(branch) = &worktree.branch
        && moved_and_pushed(&worktree.path, branch)
        && git::is_ancestor(&worktree.path, "HEAD", &format!("origin/{default}"))
    {
        reasons.push(format!("its branch is merged into {default}"));
    }
    if reasons.is_empty() {
        return None;
    }
    Some(Candidate {
        repo: repo.to_owned(),
        main: main.to_path_buf(),
        path: worktree.path.clone(),
        relative,
        reasons,
        safety,
        plan: plan.cloned(),
        default_branch: default_branch.map(str::to_owned),
    })
}

/// Whether the branch was pushed and has moved since it was created. A branch nobody
/// committed to is also "in" the default branch, but there's nothing merged about it.
fn moved_and_pushed(path: &Path, branch: &str) -> bool {
    if !git::has_upstream(path) {
        return false;
    }
    let (Some(start), Ok(head)) = (git::branch_start(path, branch), git::head(path)) else {
        return false;
    };
    start != head
}

/// Warns when the worktree has commits dated after its plan's last log entry.
fn warn_unlogged(candidate: &Candidate) {
    let (Some(plan), Some(default)) = (&candidate.plan, &candidate.default_branch) else {
        return;
    };
    let Ok(dates) = git::commit_dates(&candidate.path, &format!("origin/{default}..HEAD")) else {
        return;
    };
    let last = plan.log.last().map(|entry| entry.date.as_str());
    let unlogged = dates
        .iter()
        .filter(|date| last.is_none_or(|last| date.as_str() > last))
        .count();
    if unlogged > 0 {
        let stem = plan.file_name.trim_end_matches(".md");
        ui::warn(format_args!(
            "{}: {unlogged} commit(s) newer than the last progress log entry in notes/plans/{}; \
             log what they did with `wb plan note {stem} \"...\"`",
            candidate.relative, plan.file_name
        ));
    }
}
