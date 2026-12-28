//! `wb sync`: clone the repos workbay.toml lists that are missing, and fetch the rest,
//! fast-forwarding each main clone when it's clean and on its default branch. Repos
//! sync in parallel.

use std::path::Path;

use anyhow::{Result, bail};

use crate::cli::SyncArgs;
use crate::manifest::Repo;
use crate::workspace::Workspace;
use crate::{git, manifest, parallel, ui};

pub fn run(args: &SyncArgs) -> Result<()> {
    let mut workspace = Workspace::discover()?;
    // The workspace repo first, so repos a teammate added to workbay.toml are cloned below.
    if args.repos.is_empty() && update_workspace(&workspace.root) {
        workspace = Workspace::open(&workspace.root)?;
    }
    let mut selected: Vec<Repo> = Vec::new();
    if args.repos.is_empty() {
        selected.clone_from(&workspace.manifest.repos);
    } else {
        for name in &args.repos {
            match workspace.manifest.repo(name) {
                Some(repo) => selected.push(repo.clone()),
                None => bail!("'{name}' isn't in workbay.toml (see `wb repo ls`)"),
            }
        }
    }
    if selected.is_empty() {
        ui::note("no repos in workbay.toml yet; add one with `wb repo add <url>`");
        return Ok(());
    }
    std::fs::create_dir_all(workspace.repos_dir())?;

    let results = parallel::map(&selected, parallel::MAX_JOBS, |repo| {
        let result = sync_one(&workspace, repo);
        match &result {
            Ok(outcome) => ui::note(format_args!("{}: {}", repo.name, outcome.message)),
            Err(err) => ui::warn(format_args!("{}: {err:#}", repo.name)),
        }
        result
    });

    let mut failed = 0;
    for (repo, result) in selected.iter().zip(&results) {
        match result {
            Ok(outcome) => {
                // Record a default branch the manifest didn't have yet.
                if let Some(branch) = &outcome.default_branch
                    && repo.default_branch.is_empty()
                {
                    let mut updated = repo.clone();
                    updated.default_branch.clone_from(branch);
                    manifest::upsert_repo(&workspace.manifest_path(), &updated)?;
                }
            }
            Err(_) => failed += 1,
        }
    }

    if args.repos.is_empty() {
        for name in workspace.cloned_repos()? {
            if workspace.manifest.repo(&name).is_none() {
                ui::note(format_args!(
                    "repos/{name} isn't in workbay.toml; add it with `wb repo add` or by hand"
                ));
            }
        }
    }
    if failed > 0 {
        bail!("{} failed to sync", ui::count(failed, "repo", "repos"));
    }
    Ok(())
}

/// Brings the workspace repo up to its upstream when that's safe: a fast-forward that
/// touches no uncommitted file (git refuses otherwise). Diverged or blocked, it changes
/// nothing and says what to run. Returns whether it moved.
fn update_workspace(root: &Path) -> bool {
    if !root.join(".git").exists() {
        return false;
    }
    let Ok(Some(branch)) = git::current_branch(root) else {
        return false;
    };
    // Only a branch that tracks origin: `wb backup` pushes there.
    let Some(upstream) = git::upstream(root, &branch).filter(|u| u.starts_with("origin/")) else {
        return false;
    };
    if let Err(err) = git::fetch(root) {
        ui::warn(format_args!("workspace: couldn't fetch: {err:#}"));
        return false;
    }
    let count = |range: &str| git::count_commits(root, range).unwrap_or(0);
    let (behind, ahead) = (count("HEAD..@{upstream}"), count("@{upstream}..HEAD"));
    let commits = |n: usize| {
        if n == 1 {
            "1 commit".to_owned()
        } else {
            format!("{n} commits")
        }
    };
    match (behind, ahead) {
        (0, _) => {
            ui::note(format_args!(
                "workspace: {branch} is up to date with {upstream}"
            ));
            false
        }
        (behind, 0) => {
            if let Ok(true) = git::fast_forward(root, &upstream) {
                ui::note(format_args!(
                    "workspace: fast-forwarded {branch} ({})",
                    commits(behind)
                ));
                true
            } else {
                ui::warn(format_args!(
                    "workspace: {} behind {upstream}, but uncommitted changes are in the way; \
                     commit or stash them, then run `git pull` in the workspace",
                    commits(behind)
                ));
                false
            }
        }
        (behind, ahead) => {
            ui::warn(format_args!(
                "workspace: {} here and {} on {upstream} that the other doesn't have; run \
                 `git pull --rebase` in the workspace, then `wb backup`",
                commits(ahead),
                commits(behind)
            ));
            false
        }
    }
}

struct Outcome {
    message: String,
    default_branch: Option<String>,
}

fn sync_one(workspace: &Workspace, repo: &Repo) -> Result<Outcome> {
    let dir = workspace.repo_dir(&repo.name);
    if !dir.join(".git").exists() {
        git::clone(&repo.url, &dir, true)?;
        let default_branch = git::default_branch(&dir).ok();
        return Ok(Outcome {
            message: "cloned".to_owned(),
            default_branch,
        });
    }
    git::fetch(&dir)?;
    let default_branch = git::default_branch(&dir)?;
    let current = git::current_branch(&dir)?;
    let clean = git::change_count(&dir, git::Untracked::Exclude)? == 0;
    let message = if current.as_deref() == Some(default_branch.as_str()) && clean {
        let before = git::head(&dir).ok();
        if git::fast_forward(&dir, &format!("origin/{default_branch}"))? {
            let moved = before
                .as_deref()
                .and_then(|before| {
                    git::count_commits(&dir, &format!("{}..HEAD", before.trim())).ok()
                })
                .unwrap_or(0);
            match moved {
                0 => format!("fetched; {default_branch} is up to date"),
                1 => format!("fetched; fast-forwarded {default_branch} (1 commit)"),
                n => format!("fetched; fast-forwarded {default_branch} ({n} commits)"),
            }
        } else {
            format!("fetched, but can't fast-forward {default_branch}; check it by hand")
        }
    } else {
        format!("fetched; the main clone isn't clean on {default_branch}, so it was left alone")
    };
    Ok(Outcome {
        message,
        default_branch: Some(default_branch),
    })
}
