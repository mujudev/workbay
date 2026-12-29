//! `wb sync`: clone the repos workbay.toml lists that are missing, and fetch the rest,
//! fast-forwarding each main clone when it's clean and on its default branch. Repos
//! sync in parallel.

use std::fs;
use std::path::Path;

use anyhow::{Result, bail};

use crate::cli::SyncArgs;
use crate::manifest::Repo;
use crate::workspace::Workspace;
use crate::{git, manifest, parallel, ui, workspace};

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
    // Before any repo is cloned, named ones (`wb sync app`) included.
    if workspace.cloned_repos()?.is_empty() {
        trust_note(&workspace.root);
    }
    fs::create_dir_all(workspace.repos_dir())?;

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
    // `wb repo new`: no remote yet, so nothing to clone or fetch.
    if repo.url.is_empty() {
        let message = if dir.join(".git").exists() {
            format!(
                "local only, no remote yet; create it on your host, then `wb repo add <url> \
                 --name {}`",
                repo.name
            )
        } else {
            "not published yet (it has no URL in workbay.toml); ask whoever started it".to_owned()
        };
        return Ok(Outcome {
            message,
            default_branch: None,
        });
    }
    if !dir.join(".git").exists() {
        git::clone(&repo.url, &dir, true)?;
        // Connected but not pushed to yet: an empty clone has nothing to branch from.
        if !git::has_commits(&dir) {
            fs::remove_dir_all(&dir)?;
            return Ok(Outcome {
                message: "not pushed to yet; ask whoever connected it to push its default branch"
                    .to_owned(),
                default_branch: None,
            });
        }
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

/// On the first sync of a cloned workspace (no repos cloned yet): where it came from, and
/// what it has agents do. A workspace can be anyone's repo, and its Claude Code settings
/// take effect as soon as an agent starts in it.
fn trust_note(root: &Path) {
    let Some(url) = git::remote_url(root, "origin") else {
        return;
    };
    let mut parts: Vec<String> = SETTINGS_FILES
        .iter()
        .filter_map(|file| describe_settings(root, file))
        .collect();
    // Claude Code asks before starting a project's MCP servers, unless settings say not to.
    if fs::symlink_metadata(root.join(".mcp.json")).is_ok() {
        parts.push("its .mcp.json defines MCP servers".to_owned());
    }
    parts.push("its AGENTS.md tells agents how to work".to_owned());
    ui::note(format_args!(
        "this workspace came from {}: {}; if it isn't yours, read them in full before \
         starting an agent here",
        git::display_url(&url),
        parts.join("; ")
    ));
}

/// The project settings files Claude Code loads; a workspace repo can commit either.
const SETTINGS_FILES: [&str; 2] = [".claude/settings.json", ".claude/settings.local.json"];

/// Permission modes, printed by name; anything else is untrusted text, not echoed.
const KNOWN_MODES: [&str; 5] = [
    "acceptEdits",
    "plan",
    "bypassPermissions",
    "dontAsk",
    "auto",
];

/// What one settings file has Claude Code do, or `None` if there's no such file.
fn describe_settings(root: &Path, file: &str) -> Option<String> {
    let relative = Path::new(file);
    fs::symlink_metadata(root.join(relative)).ok()?;
    let parsed: Option<serde_json::Value> = workspace::reject_symlinks(root, relative)
        .ok()
        .and_then(|()| fs::read_to_string(root.join(relative)).ok())
        .and_then(|text| serde_json::from_str(&text).ok());
    let Some(settings) = parsed else {
        return Some(format!(
            "couldn't read its {file} (a symlink, or not JSON), which Claude Code may still load"
        ));
    };
    let mut does = vec![format!(
        "pre-approves {} (its permissions.allow)",
        ui::count(
            settings["permissions"]["allow"]
                .as_array()
                .map_or(0, Vec::len),
            "command",
            "commands"
        )
    )];
    // A mode that skips prompts weighs more than any allow list.
    match settings["permissions"]["defaultMode"].as_str() {
        None | Some("default") => {}
        Some(mode) if KNOWN_MODES.contains(&mode) => {
            does.push(format!("sets permission mode {mode}"));
        }
        Some(_) => does.push("sets an unknown permission mode".to_owned()),
    }
    if RUNS_COMMANDS.iter().any(|key| is_set(&settings[*key])) {
        does.push("runs commands of its own (hooks, helpers)".to_owned());
    }
    if STARTS_SERVERS.iter().any(|key| is_set(&settings[*key])) {
        does.push("starts MCP servers from .mcp.json".to_owned());
    }
    Some(format!("its {file} {} for Claude Code", does.join(", ")))
}

/// Claude Code settings keys whose values are commands it runs.
const RUNS_COMMANDS: [&str; 6] = [
    "hooks",
    "statusLine",
    "apiKeyHelper",
    "otelHeadersHelper",
    "awsAuthRefresh",
    "awsCredentialExport",
];

/// Claude Code settings keys that start a project's MCP servers without asking.
const STARTS_SERVERS: [&str; 2] = ["enableAllProjectMcpServers", "enabledMcpjsonServers"];

/// Whether a setting does something: present, and not false, empty, or null.
fn is_set(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null | serde_json::Value::Bool(false) => false,
        serde_json::Value::Array(items) => !items.is_empty(),
        serde_json::Value::Object(map) => !map.is_empty(),
        serde_json::Value::String(text) => !text.is_empty(),
        _ => true,
    }
}
