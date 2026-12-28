//! `wb clean`: removes worktrees whose work is finished. A worktree is finished when its
//! owning plan is done or abandoned, its pull request is merged, or its pushed branch is
//! already in the default branch. Removal never loses work: it refuses as
//! `wb worktree rm` does.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::cli::CleanArgs;
use crate::commands::plan;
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
    let plans = plans::load_all(&workspace.root)?;
    let online = !args.offline && github::is_available();
    let candidates = find_candidates(&workspace, &plans, online)?;

    if candidates.is_empty() {
        ui::note(
            "nothing to clean: no worktree has a done plan or a merged branch (merged branches \
             as of the last fetch; `wb sync` fetches)",
        );
        return Ok(());
    }
    let mut removed = Vec::new();
    for candidate in &candidates {
        let reasons = candidate.reasons.join("; ");
        warn_unlogged(&workspace, candidate);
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
        ui::note(format_args!(
            "removed {}",
            ui::count(removed.len(), "worktree", "worktrees")
        ));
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
    let plan = plans::claiming_plan(plans, repo, &relative, worktree.branch.as_deref());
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
    if let Some(pr) = pr.filter(|pr| merged_with_head(pr, &worktree.path)) {
        reasons.push(format!("pull request {} is merged", pr.number));
        // After a squash merge the branch's commits aren't on any remote, but every one
        // of them is in the merged pull request.
        safety = Safety::KeepChanges;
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
    // Merged, but its plan doesn't know yet: removing the worktree leaves the plan
    // pointing at nothing.
    if let Some(plan) = plan.filter(|plan| plan.is_open()) {
        reasons.push(format!(
            "plan {} is still {}: finish it with `wb plan done {}`",
            plan.file_name.trim_end_matches(".md"),
            plan.status(),
            plans::command_name(plan)
        ));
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

/// Whether `pr` is merged and holds every commit of the worktree: its head is HEAD, or
/// comes after it. GitHub matches pull requests by branch name only, so a merged one can
/// be an old pull request from an earlier branch with the same name.
fn merged_with_head(pr: &PullRequest, path: &Path) -> bool {
    let Some(pr_head) = pr.head.as_deref().filter(|_| pr.state == "MERGED") else {
        return false;
    };
    git::head(path).is_ok_and(|head| head == pr_head) || git::is_ancestor(path, "HEAD", pr_head)
}

/// Whether the branch was pushed and has moved since it was created. A branch nobody
/// committed to is also "in" the default branch, but there's nothing merged about it.
/// "Pushed" is the branch's upstream setting, which outlives the remote branch: GitHub
/// deletes merged branches, and fetches prune them.
fn moved_and_pushed(path: &Path, branch: &str) -> bool {
    if !git::has_push_target(path, branch) {
        return false;
    }
    let (Some(start), Ok(head)) = (git::branch_start(path, branch), git::head(path)) else {
        return false;
    };
    start != head
}

fn warn_unlogged(workspace: &Workspace, candidate: &Candidate) {
    if let (Some(plan), Some(default)) = (&candidate.plan, &candidate.default_branch) {
        plan::warn_unlogged(
            workspace,
            plan,
            &candidate.repo,
            &candidate.path,
            &candidate.relative,
            default,
        );
    }
}
