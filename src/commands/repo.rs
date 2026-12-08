//! `wb repo`: the repos a workspace uses.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::cli::RepoCommand;
use crate::commands::vars;
use crate::manifest::Repo;
use crate::workspace::Workspace;
use crate::{git, manifest, ui};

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

fn add(workspace: &Workspace, url: &str, name: Option<&str>, why: Option<&str>) -> Result<()> {
    let name = match name {
        Some(name) => name.to_owned(),
        None => name_from_url(url)
            .with_context(|| format!("can't tell a repo name from '{url}'; pass --name"))?,
    };
    vars::validate_name("repo", &name)?;
    let dest = workspace.repo_dir(&name);
    if dest.exists() {
        bail!("repos/{name} already exists");
    }
    // Store local paths absolute, so `wb sync` works from anywhere.
    let url = match fs::canonicalize(url) {
        Ok(path) if Path::new(url).exists() => path.display().to_string(),
        _ => url.to_owned(),
    };

    fs::create_dir_all(workspace.repos_dir())?;
    git::clone(&url, &dest, false)?;
    let default_branch = git::default_branch(&dest)?;
    let why = why.unwrap_or_default().to_owned();
    manifest::upsert_repo(
        &workspace.manifest_path(),
        &Repo {
            name: name.clone(),
            url,
            default_branch: default_branch.clone(),
            why: why.clone(),
        },
    )?;
    ui::note(format_args!(
        "cloned {name} (default branch: {default_branch}) and added it to workbay.toml"
    ));
    if why.is_empty() {
        ui::note(format_args!(
            "tip: record why the workspace needs it: `wb repo add` again with --why, or edit `why` in workbay.toml"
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
        println!("{}", serde_json::to_string_pretty(&listed)?);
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
                    "repos/{name} has {changes} uncommitted change(s); commit them or pass --force"
                );
            }
            let unpushed = git::unpushed_branch_commits(&dir)?;
            if unpushed > 0 {
                bail!(
                    "repos/{name} has {unpushed} commit(s) not on any remote; push them or pass --force"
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
