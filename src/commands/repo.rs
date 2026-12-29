//! `wb repo`: the repos a workspace uses.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::cli::RepoCommand;
use crate::commands::vars;
use crate::manifest::Repo;
use crate::workspace::Workspace;
use crate::{git, json, manifest, plans, shell, ui};

pub fn run(command: &RepoCommand) -> Result<()> {
    let workspace = Workspace::discover()?;
    match command {
        RepoCommand::Add { url, name, why } => {
            add(&workspace, url, name.as_deref(), why.as_deref())
        }
        RepoCommand::List { json } => list(&workspace, *json),
        RepoCommand::Remove { name, force } => remove(&workspace, name, *force),
    }
}

/// Clones a repo for `wb repo add`, saying what to check when it fails.
fn clone(url: &str, dest: &Path) -> Result<()> {
    git::clone(url, dest, false).with_context(|| {
        format!(
            "couldn't clone {} (check the URL or path, and that you can reach it)",
            git::display_url(url)
        )
    })
}

fn add(workspace: &Workspace, url: &str, name: Option<&str>, why: Option<&str>) -> Result<()> {
    let named = name.is_some();
    let name = match name {
        Some(name) => name.to_owned(),
        None => name_from_url(url)
            .with_context(|| format!("can't tell a repo name from '{url}'; pass --name"))?,
    };
    vars::validate_name("repo", &name)?;
    let dest = workspace.repo_dir(&name);
    // Store local paths absolute, so `wb sync` works from anywhere.
    let given = url;
    let local = Path::new(url).exists();
    let url = match fs::canonicalize(url) {
        Ok(path) if local => path.display().to_string(),
        _ => url.to_owned(),
    };
    // Adding a repo that's already in the workspace updates its reason, and clones it if
    // it isn't cloned here yet (a teammate added it, say).
    let recorded = workspace.manifest.repo(&name);
    if let Some(recorded) = recorded.filter(|_| dest.exists()) {
        if recorded.url != url {
            bail!(
                "'{name}' is already in the workspace with another URL ({}); pass --name to add this one under another name",
                recorded.url
            );
        }
        let Some(why) = why.filter(|why| !why.trim().is_empty()) else {
            bail!(
                "'{name}' is already in the workspace; pass --why \"<reason>\" to record why it's needed"
            );
        };
        manifest::upsert_repo(
            &workspace.manifest_path(),
            &Repo {
                why: why.trim().to_owned(),
                ..recorded.clone()
            },
        )?;
        ui::note(format_args!(
            "updated the reason for {name} in workbay.toml"
        ));
        return Ok(());
    }
    if dest.exists() {
        bail!(
            "repos/{name} already exists but isn't in workbay.toml; move it away, or pass --name to add the repo under another name"
        );
    }

    if let Some(recorded) = recorded
        && recorded.url != url
    {
        bail!(
            "'{name}' is already in the workspace with another URL ({}); pass --name to add this one under another name",
            recorded.url
        );
    }

    fs::create_dir_all(workspace.repos_dir())?;
    clone(&url, &dest)?;
    let default_branch = git::default_branch(&dest)?;
    let why = why
        .map(|why| why.trim().to_owned())
        .or_else(|| recorded.map(|recorded| recorded.why.clone()))
        .unwrap_or_default();
    manifest::upsert_repo(
        &workspace.manifest_path(),
        &Repo {
            name: name.clone(),
            url: url.clone(),
            default_branch: default_branch.clone(),
            why: why.clone(),
        },
    )?;
    ui::note(format_args!(
        "cloned {name} (default branch: {default_branch}) and added it to workbay.toml"
    ));
    if local {
        ui::warn(format_args!(
            "workbay.toml records {name}'s URL as a local path, {url}; teammates who clone the \
             workspace won't have it, so prefer the repo's shared URL"
        ));
    }
    ui::note(format_args!(
        "commit it: `{}`",
        plans::commit_command(
            manifest::FILE_NAME,
            "workspace",
            &format!("add repo {name}")
        )
    ));
    if why.is_empty() {
        ui::note(format_args!(
            "tip: record why the workspace needs it: `wb repo add {}{} --why \"<reason>\"`",
            shell::word(given),
            if named && name_from_url(given).as_deref() != Some(name.as_str()) {
                format!(" --name {name}")
            } else {
                String::new()
            }
        ));
    }
    println!("{}", dest.display());
    Ok(())
}

/// The repo name a URL implies: the last path segment, minus `.git`.
fn name_from_url(url: &str) -> Option<String> {
    let trimmed = url.trim_end_matches(['/', '\\']);
    let last = trimmed.rsplit(['/', ':', '\\']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty()).then(|| name.to_owned())
}

#[derive(Serialize)]
struct Listed<'a> {
    #[serde(flatten)]
    repo: &'a Repo,
    cloned: bool,
}

fn list(workspace: &Workspace, json: bool) -> Result<()> {
    let repos = &workspace.manifest.repos;
    if json {
        let listed: Vec<Listed<'_>> = repos
            .iter()
            .map(|repo| Listed {
                repo,
                cloned: workspace.repo_dir(&repo.name).join(".git").exists(),
            })
            .collect();
        json::print_list("repos", &listed)?;
        return Ok(());
    }
    if repos.is_empty() {
        ui::note("no repos yet; add one with `wb repo add <url>`");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = repos
        .iter()
        .map(|repo| {
            let cloned = workspace.repo_dir(&repo.name).join(".git").exists();
            vec![
                repo.name.clone(),
                if repo.default_branch.is_empty() {
                    "-".to_owned()
                } else {
                    repo.default_branch.clone()
                },
                if cloned {
                    "yes".to_owned()
                } else {
                    "no (run `wb sync`)".to_owned()
                },
                if repo.why.is_empty() {
                    "-".to_owned()
                } else {
                    repo.why.clone()
                },
            ]
        })
        .collect();
    anstream::print!(
        "{}",
        ui::table(&["NAME", "DEFAULT", "CLONED", "WHY"], &rows)
    );
    Ok(())
}

fn remove(workspace: &Workspace, name: &str, force: bool) -> Result<()> {
    vars::validate_name("repo", name)?;
    let dir = workspace.repo_dir(name);
    let in_manifest = workspace.manifest.repo(name).is_some();
    if !in_manifest && !dir.exists() {
        bail!("no repo named '{name}' in workbay.toml or repos/");
    }
    if dir.join(".git").exists() {
        let worktrees = git::worktrees(&dir)?;
        let extra: Vec<String> = worktrees
            .iter()
            .skip(1)
            .map(|w| workspace.relative(&w.path))
            .collect();
        if !extra.is_empty() {
            bail!(
                "{name} still has worktrees: {}; remove them first with `wb worktree rm {name} <worktree>`",
                extra.join(", ")
            );
        }
        if !force {
            let changes = git::change_count(&dir, git::Untracked::Include)?;
            if changes > 0 {
                bail!(
                    "repos/{name} has {}; commit them or pass --force",
                    ui::count(changes, "uncommitted change", "uncommitted changes")
                );
            }
            let unpushed = git::unpushed_branch_commits(&dir)?;
            if unpushed > 0 {
                bail!(
                    "repos/{name} has {} not on any remote; push them or pass --force",
                    ui::count(unpushed, "commit", "commits")
                );
            }
        }
    }
    if dir.exists() {
        fs::remove_dir_all(&dir).with_context(|| format!("couldn't delete {}", dir.display()))?;
        ui::note(format_args!("deleted repos/{name}"));
    }
    if manifest::remove_repo(&workspace.manifest_path(), name)? {
        ui::note(format_args!("removed {name} from workbay.toml"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_urls() {
        for (url, name) in [
            ("https://github.com/org/app.git", "app"),
            ("https://github.com/org/app", "app"),
            ("https://github.com/org/app/", "app"),
            ("git@github.com:org/app.git", "app"),
            ("git@host:app.git", "app"),
            ("/srv/git/app.git", "app"),
            ("../app", "app"),
        ] {
            assert_eq!(name_from_url(url).as_deref(), Some(name), "{url}");
        }
        assert_eq!(name_from_url("https://host/.git"), None);
    }
}
