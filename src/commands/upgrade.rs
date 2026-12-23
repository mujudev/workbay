//! `wb upgrade`: bring a workspace up to date with its template.
//!
//! The workspace keeps the rendering it was last built from in `.workbay/baseline/`.
//! Comparing that baseline with a fresh rendering shows exactly what the template
//! changed, never the workspace's own edits. Each file is then handled by its class
//! (see the template's `[upgrade]` rules):
//!
//! - managed: overwritten with the new version
//! - merge: JSON merged three ways; values both sides changed go to the diff
//! - init-only: created once, never touched again
//! - owned (everything else): created if missing; otherwise the template's change is
//!   written to `.workbay/upgrade.diff` for a person or agent to reconcile

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::{fs, io};

use anyhow::{Context, Result};

use crate::cli::UpgradeArgs;
use crate::commands::vars;
use crate::config::Config;
use crate::state::State;
use crate::template::{Classifier, FileClass, Rendered, Template};
use crate::workspace::Workspace;
use crate::worktree_files::{Mode, Renderer};
use crate::{json_merge, state, ui, workspace, worktree_files};

/// One change `wb upgrade` makes or reports.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Add { path: String, contents: Vec<u8> },
    Update { path: String, contents: Vec<u8> },
    Merge { path: String, contents: Vec<u8> },
    Review { path: String, detail: String },
}

impl Action {
    fn describe(&self) -> String {
        match self {
            Action::Add { path, .. } => format!("added     {path}"),
            Action::Update { path, .. } => format!("updated   {path}"),
            Action::Merge { path, .. } => format!("merged    {path}"),
            Action::Review { path, detail } if detail.is_empty() => format!("review    {path}"),
            Action::Review { path, detail } => format!("review    {path} ({detail})"),
        }
    }
}

/// Everything an upgrade would do: file changes plus the diff text for owned files.
#[derive(Debug, Default)]
struct Plan {
    actions: Vec<Action>,
    diff: String,
}

/// Labels for the two template versions in diff headers.
struct Labels {
    from: String,
    to: String,
}

pub fn run(args: &UpgradeArgs) -> Result<()> {
    let workspace = Workspace::discover()?;
    let config = Config::load()?;
    let root = workspace.root.clone();
    let old_state = State::load(&root)?;
    let template = Template::load(&workspace.manifest.workspace.template)?;
    let layers =
        template.choose_layers(workspace.manifest.workspace.layers.as_deref(), &[], &[])?;

    let mut template_vars = worktree_files::recorded_vars(&workspace, &config)?;
    vars::apply_overrides(&mut template_vars, &args.vars)?;
    vars::validate_builtin(&template_vars)?;

    let new = template.render(&layers, &template_vars)?;
    let baseline = state::read_baseline(&root)?;
    if baseline.is_none() {
        ui::note("no baseline recorded; comparing your files with the current template");
    }
    let labels = Labels {
        from: old_state.as_ref().map_or_else(
            || "none".to_owned(),
            |s| format!("{} {}", s.template, s.workbay_version),
        ),
        to: format!("{} {}", template.name, env!("CARGO_PKG_VERSION")),
    };
    let plan = plan(
        &root,
        &template.classifier()?,
        baseline.as_ref(),
        &new,
        &labels,
    )?;

    let renderer = Renderer::new(template.clone(), layers.clone(), template_vars.clone());
    let worktree_changes = worktree_files::refresh_all(&workspace, &renderer, Mode::DryRun)?;

    if args.dry_run {
        if plan.actions.is_empty() && worktree_changes.is_empty() {
            println!("Already up to date (template {}).", labels.to);
        } else {
            println!("Dry run: nothing was written. `wb upgrade` would make these changes:");
        }
        for action in &plan.actions {
            println!("  {}", action.describe());
        }
        for path in &worktree_changes {
            println!("  worktree  {path}");
        }
        if !plan.diff.is_empty() {
            println!(
                "\nTemplate changes to files this workspace owns:\n\n{}",
                plan.diff
            );
        }
        return Ok(());
    }

    apply(&root, &plan.actions)?;
    state::write_baseline(&root, &new)?;
    State {
        workbay_version: env!("CARGO_PKG_VERSION").to_owned(),
        template: template.name.clone(),
        layers,
        vars: template_vars,
        types: template.types.clone(),
    }
    .save(&root)?;
    if !plan.diff.is_empty() {
        append_upgrade_diff(&root, &labels, &plan.diff)?;
    }
    // After the workspace's own upgrade is recorded: worktrees are a separate step.
    let worktree_changes = worktree_files::refresh_all(&workspace, &renderer, Mode::Write)?;

    if plan.actions.is_empty() && worktree_changes.is_empty() {
        println!("Already up to date (template {}).", labels.to);
        return Ok(());
    }
    for action in &plan.actions {
        println!("  {}", action.describe());
    }
    for path in &worktree_changes {
        println!("  worktree  {path}");
    }
    println!(
        "Upgraded from template {} to {}. Review with `git diff` and commit.",
        labels.from, labels.to
    );
    if !plan.diff.is_empty() {
        println!(
            "Template changes to reconcile by hand: {}/{}",
            state::DIR_NAME,
            state::UPGRADE_DIFF
        );
    }
    Ok(())
}

fn plan(
    root: &Path,
    classifier: &Classifier,
    baseline: Option<&Rendered>,
    new: &Rendered,
    labels: &Labels,
) -> Result<Plan> {
    let empty = BTreeMap::new();
    let old_files = baseline.map_or(&empty, |b| &b.files);
    let mut plan = Plan::default();

    for (path, new_contents) in &new.files {
        if workspace::reject_symlinks(root, Path::new(path)).is_err() {
            plan.actions.push(Action::Review {
                path: path.clone(),
                detail: "symlink; not touched".to_owned(),
            });
            continue;
        }
        let class = classifier.classify(path);
        let current = read_optional(&root.join(path))?;
        let old = old_files.get(path);
        let Some(current) = current else {
            if class != FileClass::InitOnly {
                plan.actions.push(Action::Add {
                    path: path.clone(),
                    contents: new_contents.clone(),
                });
            }
            continue;
        };
        match class {
            FileClass::InitOnly => {}
            // A file the template didn't write last time, which the workspace already has,
            // is the workspace's (a scaffold it kept before the template had the type,
            // say): report it once instead of replacing it. With no baseline at all,
            // there's nothing to tell them apart, and managed files are overwritten.
            FileClass::Managed if baseline.is_some() && old.is_none() => {
                if &current != new_contents {
                    let _ = writeln!(
                        plan.diff,
                        "### {path}\nThe template now manages this file, and the next `wb upgrade` \
                         replaces this workspace's copy with the template's version, shown here. \
                         Fold anything worth keeping into the template (or list the file under \
                         `init_only` in it) before then.\n"
                    );
                    plan.diff.push_str(&unified(
                        &current,
                        new_contents,
                        &format!("workspace: {path}"),
                        &format!("template {}: {path}", labels.to),
                    ));
                    plan.diff.push('\n');
                    plan.actions.push(Action::Review {
                        path: path.clone(),
                        detail: "now managed".to_owned(),
                    });
                }
            }
            FileClass::Managed => {
                if &current != new_contents {
                    plan.actions.push(Action::Update {
                        path: path.clone(),
                        contents: new_contents.clone(),
                    });
                }
            }
            FileClass::Merge => plan_merge(&mut plan, path, &current, old, new_contents, labels),
            FileClass::Owned => plan_owned(&mut plan, path, &current, old, new_contents, labels),
        }
    }

    // Files the template no longer has: report, never delete.
    for path in old_files.keys() {
        if !new.files.contains_key(path) && root.join(path).exists() {
            let _ = writeln!(
                plan.diff,
                "### {path}\nThe template no longer includes this file. Delete it if the workspace doesn't need it.\n"
            );
            plan.actions.push(Action::Review {
                path: path.clone(),
                detail: "removed from template".to_owned(),
            });
        }
    }
    Ok(plan)
}

fn plan_owned(
    plan: &mut Plan,
    path: &str,
    current: &[u8],
    old: Option<&Vec<u8>>,
    new: &[u8],
    labels: &Labels,
) {
    if old.is_some_and(|old| old == new) || current == new {
        return;
    }
    let _ = writeln!(plan.diff, "### {path}");
    if let Some(old) = old {
        plan.diff.push_str(&unified(
            old,
            new,
            &format!("template {}: {path}", labels.from),
            &format!("template {}: {path}", labels.to),
        ));
    } else {
        plan.diff.push_str(
            "(no baseline for this file; showing your copy against the current template)\n",
        );
        plan.diff.push_str(&unified(
            current,
            new,
            &format!("workspace: {path}"),
            &format!("template {}: {path}", labels.to),
        ));
    }
    plan.diff.push('\n');
    plan.actions.push(Action::Review {
        path: path.to_owned(),
        detail: String::new(),
    });
}

fn plan_merge(
    plan: &mut Plan,
    path: &str,
    current: &[u8],
    old: Option<&Vec<u8>>,
    new: &[u8],
    labels: &Labels,
) {
    let parsed = (
        serde_json::from_slice::<serde_json::Value>(current),
        old.map_or(Ok(serde_json::json!({})), |old| serde_json::from_slice(old)),
        serde_json::from_slice::<serde_json::Value>(new),
    );
    let (Ok(current_json), Ok(old_json), Ok(new_json)) = parsed else {
        // Not mergeable as JSON (someone broke the file?): treat it as owned.
        plan_owned(plan, path, current, old, new, labels);
        return;
    };
    let merged = json_merge::three_way(&current_json, &old_json, &new_json);
    if merged.value != current_json {
        let mut text = serde_json::to_string_pretty(&merged.value).expect("JSON values serialize");
        text.push('\n');
        plan.actions.push(Action::Merge {
            path: path.to_owned(),
            contents: text.into_bytes(),
        });
    }
    for pointer in &merged.conflicts {
        let lookup = if pointer == "/" { "" } else { pointer.as_str() };
        let show = |value: &serde_json::Value| {
            value.pointer(lookup).map_or_else(
                || "(absent)\n".to_owned(),
                |v| {
                    format!(
                        "{}\n",
                        serde_json::to_string_pretty(v).expect("JSON values serialize")
                    )
                },
            )
        };
        let _ = writeln!(
            plan.diff,
            "### {path}: \"{pointer}\" (changed in both the template and this workspace)"
        );
        plan.diff.push_str(&unified(
            show(&old_json).as_bytes(),
            show(&new_json).as_bytes(),
            &format!("template {}: {path}#{pointer}", labels.from),
            &format!("template {}: {path}#{pointer}", labels.to),
        ));
        plan.diff.push('\n');
        plan.actions.push(Action::Review {
            path: path.to_owned(),
            detail: format!("\"{pointer}\""),
        });
    }
}

fn unified(old: &[u8], new: &[u8], old_label: &str, new_label: &str) -> String {
    match (std::str::from_utf8(old), std::str::from_utf8(new)) {
        (Ok(old), Ok(new)) => similar::TextDiff::from_lines(old, new)
            .unified_diff()
            .context_radius(3)
            .header(old_label, new_label)
            .to_string(),
        _ => "(binary file changed)\n".to_owned(),
    }
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("couldn't read {}", path.display())),
    }
}

fn apply(root: &Path, actions: &[Action]) -> Result<()> {
    for action in actions {
        let (Action::Add { path, contents }
        | Action::Update { path, contents }
        | Action::Merge { path, contents }) = action
        else {
            continue;
        };
        workspace::reject_symlinks(root, Path::new(path))?;
        let target = root.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, contents)
            .with_context(|| format!("couldn't write {}", target.display()))?;
    }
    Ok(())
}

/// Appends this upgrade's diff to `.workbay/upgrade.diff`, keeping anything from earlier
/// upgrades that hasn't been reconciled yet.
fn append_upgrade_diff(root: &Path, labels: &Labels, diff: &str) -> Result<()> {
    workspace::reject_symlinks(root, &Path::new(state::DIR_NAME).join(state::UPGRADE_DIFF))?;
    let path = state::upgrade_diff_path(root);
    let mut text = read_optional(&path)?
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    if !text.is_empty() && !text.ends_with("\n\n") {
        text.push('\n');
    }
    let _ = write!(
        text,
        "# Workspace upgrade: template {} -> {}\n\
         #\n\
         # These are the template's changes to files this workspace owns. They were NOT applied.\n\
         # Bring each one into the workspace copy, keeping the workspace's own edits, then delete\n\
         # this file. Changes to AGENTS.md and agent configuration need the user's approval.\n\n{diff}",
        labels.from, labels.to
    );
    fs::write(&path, text).with_context(|| format!("couldn't write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::UpgradeRules;

    fn rendered(files: &[(&str, &str)]) -> Rendered {
        Rendered {
            files: files
                .iter()
                .map(|(p, c)| ((*p).to_owned(), c.as_bytes().to_vec()))
                .collect(),
        }
    }

    fn classifier() -> Classifier {
        Classifier::new(&UpgradeRules {
            managed: vec!["managed.md".to_owned()],
            merge: vec!["settings.json".to_owned()],
            init_only: vec!["once.md".to_owned()],
        })
        .unwrap()
    }

    fn labels() -> Labels {
        Labels {
            from: "t 1".to_owned(),
            to: "t 2".to_owned(),
        }
    }

    fn write(root: &Path, files: &[(&str, &str)]) {
        for (path, contents) in files {
            fs::write(root.join(path), contents).unwrap();
        }
    }

    #[test]
    fn handles_each_file_class() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let old = rendered(&[
            ("managed.md", "v1\n"),
            ("owned.md", "line\n"),
            ("untouched.md", "same\n"),
            ("once.md", "first\n"),
            ("gone.md", "bye\n"),
            ("settings.json", r#"{"allow": ["a"]}"#),
        ]);
        let new = rendered(&[
            ("managed.md", "v2\n"),
            ("owned.md", "line\nadded by template\n"),
            ("untouched.md", "same\n"),
            ("once.md", "second\n"),
            ("fresh.md", "new file\n"),
            ("settings.json", r#"{"allow": ["a", "b"]}"#),
        ]);
        write(
            root,
            &[
                ("managed.md", "v1 edited\n"),
                ("owned.md", "line\nmine\n"),
                ("untouched.md", "my edit\n"),
                ("once.md", "first\n"),
                ("gone.md", "bye\n"),
                ("settings.json", r#"{"allow": ["a", "mine"]}"#),
            ],
        );

        let plan = plan(root, &classifier(), Some(&old), &new, &labels()).unwrap();
        let described: Vec<String> = plan.actions.iter().map(Action::describe).collect();
        assert_eq!(
            described,
            vec![
                "added     fresh.md",
                "updated   managed.md",
                "review    owned.md",
                "merged    settings.json",
                "review    gone.md (removed from template)",
            ]
        );
        assert!(plan.diff.contains("+added by template"), "{}", plan.diff);
        assert!(
            plan.diff.contains("--- template t 1: owned.md"),
            "{}",
            plan.diff
        );
        assert!(!plan.diff.contains("untouched.md"));
        let merged = plan.actions.iter().find_map(|a| match a {
            Action::Merge { contents, .. } => Some(String::from_utf8(contents.clone()).unwrap()),
            _ => None,
        });
        let merged: serde_json::Value = serde_json::from_str(&merged.unwrap()).unwrap();
        assert_eq!(merged, serde_json::json!({"allow": ["a", "mine", "b"]}));
    }

    #[test]
    fn up_to_date_workspace_has_no_actions() {
        let dir = tempfile::tempdir().unwrap();
        let files = [("managed.md", "v1\n"), ("owned.md", "x\n")];
        write(dir.path(), &files);
        let both = rendered(&files);
        let plan = plan(dir.path(), &classifier(), Some(&both), &both, &labels()).unwrap();
        assert!(plan.actions.is_empty(), "{:?}", plan.actions);
        assert_eq!(plan.diff, "");
    }

    #[test]
    fn missing_init_only_files_stay_missing() {
        let dir = tempfile::tempdir().unwrap();
        let new = rendered(&[("once.md", "x\n")]);
        let plan = plan(dir.path(), &classifier(), None, &new, &labels()).unwrap();
        assert_eq!(plan.actions, Vec::new());
    }

    #[test]
    fn json_conflicts_go_to_the_diff() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[("settings.json", r#"{"model": "mine"}"#)]);
        let old = rendered(&[("settings.json", r#"{"model": "a"}"#)]);
        let new = rendered(&[("settings.json", r#"{"model": "b"}"#)]);
        let plan = plan(dir.path(), &classifier(), Some(&old), &new, &labels()).unwrap();
        assert_eq!(plan.actions.len(), 1);
        assert_eq!(
            plan.actions[0].describe(),
            "review    settings.json (\"/model\")"
        );
        assert!(
            plan.diff.contains("-\"a\"") && plan.diff.contains("+\"b\""),
            "{}",
            plan.diff
        );
    }
}
