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
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;
use std::{fs, io};

use anyhow::{Context, Result, bail};

use crate::cli::UpgradeArgs;
use crate::commands::{plan, vars};
use crate::config::Config;
use crate::doc_types::{self, DocType};
use crate::state::State;
use crate::template::{Classifier, FileClass, Rendered, Template};
use crate::workspace::Workspace;
use crate::worktree_files::{Mode, Renderer};
use crate::{decision_log, git, json_merge, plans, state, ui, workspace, worktree_files};

/// One change `wb upgrade` makes or reports.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Add {
        path: String,
        contents: Vec<u8>,
    },
    Update {
        path: String,
        contents: Vec<u8>,
    },
    Merge {
        path: String,
        contents: Vec<u8>,
    },
    /// A file the workspace owns but never edited, given the template's new version.
    Refresh {
        path: String,
        contents: Vec<u8>,
    },
    Review {
        path: String,
        detail: String,
    },
}

impl Action {
    fn describe(&self) -> String {
        match self {
            Action::Add { path, .. } => format!("added     {path}"),
            Action::Update { path, .. } => format!("updated   {path}"),
            Action::Merge { path, .. } => format!("merged    {path}"),
            Action::Refresh { path, .. } => format!("updated   {path} (unedited)"),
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

impl Labels {
    /// "template default 0.3.1 -> default 0.4.0", or for a template that changed without
    /// a new workbay version (your own), "template acme 0.3.1 (changed since the last
    /// upgrade)".
    fn change(&self) -> String {
        if self.from == self.to {
            format!("template {} (changed since the last upgrade)", self.to)
        } else {
            format!("template {} -> {}", self.from, self.to)
        }
    }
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
    // Checked before anything is written, so a log that can't be split stops the upgrade.
    let log = if args.split_decisions {
        Some(read_log(&workspace, &template)?)
    } else {
        None
    };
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

    let worktree_vars = worktree_files::personal_vars(&config, template_vars.clone())?;
    let renderer = Renderer::new(template.clone(), layers.clone(), worktree_vars);
    let worktree_changes = worktree_files::refresh_all(&workspace, &renderer, Mode::DryRun)?;

    let types = type_changes(
        old_state.as_ref().map(|state| &state.types),
        &template.types,
    );
    if args.dry_run {
        return dry_run(
            &workspace,
            &template,
            &plan,
            &worktree_changes,
            &types,
            log.as_ref(),
            &labels,
        );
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
    let split = match &log {
        Some(log) => split(&workspace, log, &new)?,
        None => Vec::new(),
    };
    suggest_split(&workspace, &template, log.is_some());

    report(&plan, &types, &worktree_changes, &split, &labels);
    Ok(())
}

/// What an upgrade did, after it did it.
fn report(
    plan: &Plan,
    types: &[String],
    worktree_changes: &[String],
    split: &[String],
    labels: &Labels,
) {
    if plan.actions.is_empty()
        && worktree_changes.is_empty()
        && split.is_empty()
        && types.is_empty()
    {
        println!("Already up to date (template {}).", labels.to);
        return;
    }
    for action in &plan.actions {
        println!("  {}", action.describe());
    }
    for change in types {
        println!("  type      {change}");
    }
    for path in worktree_changes {
        println!("  worktree  {path}");
    }
    for path in split {
        println!("  split     {} -> {path}", decision_log::LOG);
    }
    if labels.from == labels.to {
        println!(
            "Upgraded to the current template {}. Review with `git diff` and commit.",
            labels.to
        );
    } else {
        println!(
            "Upgraded from template {} to {}. Review with `git diff` and commit.",
            labels.from, labels.to
        );
    }
    if !plan.diff.is_empty() {
        println!(
            "Template changes to reconcile by hand: {}/{}",
            state::DIR_NAME,
            state::UPGRADE_DIFF
        );
    }
}

fn dry_run(
    workspace: &Workspace,
    template: &Template,
    plan: &Plan,
    worktree_changes: &[String],
    types: &[String],
    log: Option<&Log>,
    labels: &Labels,
) -> Result<()> {
    let split = match log {
        Some(log) => {
            let existing = decision_files(workspace, &log.doc_type)?;
            log.file_names(existing)
                .into_iter()
                .map(|(_, file_name)| format!("{}/{file_name}", log.doc_type.dir))
                .collect()
        }
        None => Vec::new(),
    };
    if plan.actions.is_empty()
        && worktree_changes.is_empty()
        && split.is_empty()
        && types.is_empty()
    {
        println!("Already up to date (template {}).", labels.to);
    } else {
        println!("Dry run: nothing was written. `wb upgrade` would make these changes:");
    }
    for action in &plan.actions {
        println!("  {}", action.describe());
    }
    for change in types {
        println!("  type      {change}");
    }
    for path in worktree_changes {
        println!("  worktree  {path}");
    }
    for path in &split {
        println!("  split     {} -> {path}", decision_log::LOG);
    }
    if !plan.diff.is_empty() {
        println!(
            "\nTemplate changes to files this workspace owns:\n\n{}",
            plan.diff
        );
    }
    suggest_split(workspace, template, log.is_some());
    Ok(())
}

/// How the template's document types differ from the ones the workspace recorded, one
/// line per type: "clipping: strict false -> true", "meeting: added".
fn type_changes(old: Option<&doc_types::Types>, new: &doc_types::Types) -> Vec<String> {
    let empty = doc_types::Types::new();
    let old = old.unwrap_or(&empty);
    let mut changes = Vec::new();
    for (name, doc_type) in new {
        let Some(before) = old.get(name) else {
            changes.push(format!("{name}: added, in {}/", doc_type.dir));
            continue;
        };
        let mut fields = Vec::new();
        if before.dir != doc_type.dir {
            fields.push(format!("dir {} -> {}", before.dir, doc_type.dir));
        }
        if before.file_name != doc_type.file_name {
            fields.push(format!(
                "file_name {} -> {}",
                before.file_name, doc_type.file_name
            ));
        }
        if before.required != doc_type.required {
            fields.push(format!(
                "required [{}] -> [{}]",
                before.required.join(", "),
                doc_type.required.join(", ")
            ));
        }
        if before.strict != doc_type.strict {
            fields.push(format!("strict {} -> {}", before.strict, doc_type.strict));
        }
        if !fields.is_empty() {
            changes.push(format!("{name}: {}", fields.join(", ")));
        }
    }
    for name in old.keys().filter(|name| !new.contains_key(*name)) {
        changes.push(format!("{name}: removed (its documents stay)"));
    }
    changes
}

/// `notes/decisions.md`, read for `--split-decisions`.
struct Log {
    doc_type: DocType,
    entries: Vec<decision_log::Entry>,
    /// The log's text outside its entries, kept in the pointer file.
    rest: String,
}

impl Log {
    /// Each entry with the file name it gets, numbered after `existing`. Names are
    /// unique: with a pattern like `{slug}`, a second entry with the same title gets
    /// `-2`, and so on.
    fn file_names(&self, mut existing: Vec<String>) -> Vec<(&decision_log::Entry, String)> {
        let mut named = Vec::new();
        for entry in &self.entries {
            let slug = plans::slugify(&entry.title);
            let slug = if slug.is_empty() {
                "decision".to_owned()
            } else {
                slug
            };
            let date = entry.date.clone().unwrap_or_else(plans::today);
            let mut file_name = doc_types::file_name(&self.doc_type, &slug, &date, &existing);
            let mut n = 2;
            while existing.contains(&file_name) {
                let unique = format!("{slug}-{n}");
                file_name = doc_types::file_name(&self.doc_type, &unique, &date, &existing);
                n += 1;
            }
            existing.push(file_name.clone());
            named.push((entry, file_name));
        }
        named
    }
}

/// Reads the decision log, refusing when the split couldn't be undone with git or has
/// nowhere to go.
fn read_log(workspace: &Workspace, template: &Template) -> Result<Log> {
    let Some(doc_type) = template.types.get("decision") else {
        bail!(
            "template '{}' has no decision type, so there's nowhere to split {} into",
            template.name,
            decision_log::LOG
        );
    };
    workspace::reject_symlinks(&workspace.root, Path::new(decision_log::LOG))?;
    let path = workspace.root.join(decision_log::LOG);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            bail!("there's no {} to split", decision_log::LOG)
        }
        Err(err) => {
            return Err(err).with_context(|| format!("couldn't read {}", decision_log::LOG));
        }
    };
    // The split rewrites the log, so git must have the original: the workspace is a git
    // repo, the log is tracked, and it has no changes. A git error refuses too.
    let committed = workspace.root.join(".git").exists()
        && git::is_tracked(&workspace.root, decision_log::LOG)
        && git::has_changes(&workspace.root, decision_log::LOG).is_ok_and(|changed| !changed);
    if !committed {
        bail!(
            "{} has changes git doesn't have (or the workspace isn't a git repo); commit it \
             first, so the original stays in history",
            decision_log::LOG
        );
    }
    let decision_log::Parsed { entries, rest } = decision_log::parse_log(&text);
    if entries.is_empty() {
        bail!(
            "{} has no entries (`## ` headings) to split; delete it if the workspace doesn't need it",
            decision_log::LOG
        );
    }
    Ok(Log {
        doc_type: doc_type.clone(),
        entries,
        rest,
    })
}

fn decision_files(workspace: &Workspace, doc_type: &DocType) -> Result<Vec<String>> {
    workspace::reject_symlinks(&workspace.root, Path::new(&doc_type.dir))?;
    match fs::read_dir(workspace.root.join(&doc_type.dir)) {
        Ok(entries) => Ok(entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err).with_context(|| format!("couldn't read {}", doc_type.dir)),
    }
}

/// Writes one decision file per log entry, then replaces the log with a list of where
/// each entry went. Returns the new files' paths.
fn split(workspace: &Workspace, log: &Log, new: &Rendered) -> Result<Vec<String>> {
    let scaffold_path = log.doc_type.scaffold();
    workspace::reject_symlinks(&workspace.root, Path::new(&scaffold_path))?;
    let scaffold = match fs::read_to_string(workspace.root.join(&scaffold_path)) {
        Ok(text) => text,
        Err(_) => {
            String::from_utf8_lossy(new.files.get(&scaffold_path).map_or(&[][..], Vec::as_slice))
                .into_owned()
        }
    };
    let dir = workspace.root.join(&log.doc_type.dir);
    fs::create_dir_all(&dir).with_context(|| format!("couldn't create {}", log.doc_type.dir))?;
    let _lock = plan::lock_notes(workspace)?;
    let existing = decision_files(workspace, &log.doc_type)?;
    let mut written = Vec::new();
    let mut moved = Vec::new();
    let write_all = || -> Result<()> {
        for (entry, file_name) in log.file_names(existing) {
            let relative = format!("{}/{file_name}", log.doc_type.dir);
            let text = decision_log::render(&scaffold, entry)
                .with_context(|| format!("couldn't fill in {scaffold_path}"))?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(workspace.root.join(&relative))
                .with_context(|| format!("couldn't create {relative}"))?;
            written.push(relative.clone());
            file.write_all(text.as_bytes())
                .with_context(|| format!("couldn't write {relative}"))?;
            moved.push((entry.title.clone(), file_name));
        }
        let pointer = decision_log::pointer(&plans::today(), &log.doc_type.dir, &moved, &log.rest);
        fs::write(workspace.root.join(decision_log::LOG), pointer)
            .with_context(|| format!("couldn't write {}", decision_log::LOG))
    };
    if let Err(err) = write_all() {
        // All or nothing: the log is unchanged, so take back the files written so far.
        for relative in &written {
            let _ = fs::remove_file(workspace.root.join(relative));
        }
        return Err(err.context(format!("{} wasn't split", decision_log::LOG)));
    }
    for (entry, relative) in log.entries.iter().zip(&written) {
        if entry.date.is_none() {
            ui::warn(format_args!(
                "{relative}: the log entry had no date, so `created` is empty; fill it in"
            ));
        }
    }
    Ok(written)
}

/// Mentions `--split-decisions` when the workspace still keeps decisions in the log.
fn suggest_split(workspace: &Workspace, template: &Template, splitting: bool) {
    let Some(doc_type) = template.types.get("decision").filter(|_| !splitting) else {
        return;
    };
    if workspace::reject_symlinks(&workspace.root, Path::new(decision_log::LOG)).is_err() {
        return;
    }
    let Ok(text) = fs::read_to_string(workspace.root.join(decision_log::LOG)) else {
        return;
    };
    let count = decision_log::parse(&text).len();
    if count > 0 {
        ui::note(format_args!(
            "{} has {}; `wb upgrade --split-decisions` moves each into its \
             own file in {}/",
            decision_log::LOG,
            ui::count(count, "decision", "decisions"),
            doc_type.dir
        ));
    }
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
                    plan.diff
                        .push_str(&for_reading(&current, new_contents, path));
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
            if path == decision_log::LOG {
                // The log holds the workspace's own decisions: never suggest deleting it.
                let _ = writeln!(
                    plan.diff,
                    "### {path}\nThe template no longer includes the decision log: each decision is \
                     now its own file (`wb new decision \"<title>\"`). Keep this file. If it has \
                     entries, `wb upgrade --split-decisions` moves them into files and leaves this \
                     one as a list of links.\n"
                );
            } else {
                let _ = writeln!(
                    plan.diff,
                    "### {path}\nThe template no longer includes this file. Delete it if the workspace doesn't need it.\n"
                );
            }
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
    // Nobody edited it since the template wrote it: nothing to keep, so take the new
    // version (it shows in `git diff` before anyone commits it).
    if old.is_some_and(|old| old == current) {
        plan.actions.push(Action::Refresh {
            path: path.to_owned(),
            contents: new.to_vec(),
        });
        return;
    }
    let _ = writeln!(plan.diff, "### {path} ({})", labels.change());
    if let Some(old) = old {
        plan.diff.push_str(&unified(old, new, path));
    } else {
        plan.diff.push_str(
            "(no baseline for this file; showing your copy against the current template)\n",
        );
        plan.diff.push_str(&for_reading(current, new, path));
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
        // As values, not a patch: `git apply` takes the rest of upgrade.diff, and this
        // one is a choice to make by hand.
        let _ = writeln!(
            plan.diff,
            "### {path}: \"{pointer}\" (changed in both the template and this workspace)"
        );
        let _ = write!(
            plan.diff,
            "Template {}:\n{}Template {}:\n{}This workspace:\n{}",
            labels.from,
            show(&old_json),
            labels.to,
            show(&new_json),
            show(&current_json)
        );
        plan.diff.push('\n');
        plan.actions.push(Action::Review {
            path: path.to_owned(),
            detail: format!("\"{pointer}\""),
        });
    }
}

/// A diff of the workspace's own copy against the template's, to read, not apply: applied,
/// it would replace the workspace's edits. Indented, so `git apply` on upgrade.diff skips
/// it.
fn for_reading(workspace_copy: &[u8], template: &[u8], path: &str) -> String {
    let diff = match (
        std::str::from_utf8(workspace_copy),
        std::str::from_utf8(template),
    ) {
        (Ok(ours), Ok(theirs)) => similar::TextDiff::from_lines(ours, theirs)
            .unified_diff()
            .context_radius(3)
            .header(
                &format!("this workspace: {path}"),
                &format!("the template: {path}"),
            )
            .to_string(),
        _ => "(binary file changed)\n".to_owned(),
    };
    let mut out =
        String::from("(your copy against the template's; fold in what you want by hand)\n");
    for line in diff.lines() {
        out.push_str("    ");
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// A unified diff of `path` from `old` to `new`, with `a/` and `b/` headers so
/// `git apply` takes it.
fn unified(old: &[u8], new: &[u8], path: &str) -> String {
    let (old_label, new_label) = (format!("a/{path}"), format!("b/{path}"));
    match (std::str::from_utf8(old), std::str::from_utf8(new)) {
        (Ok(old), Ok(new)) => similar::TextDiff::from_lines(old, new)
            .unified_diff()
            .context_radius(3)
            .header(&old_label, &new_label)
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
        | Action::Merge { path, contents }
        | Action::Refresh { path, contents }) = action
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
        "# Workspace upgrade: {}\n\
         #\n\
         # These are the template's changes to files this workspace owns. They were NOT applied.\n\
         # Bring each one into the workspace copy, keeping the workspace's own edits, then delete\n\
         # this file. Changes to AGENTS.md and agent configuration need the user's approval.\n\
         # `git apply --include=<path> .workbay/upgrade.diff` applies one file's change (all of\n\
         # them without --include); it refuses where the workspace's edits overlap, so bring\n\
         # those in by hand.\n\n{diff}",
        labels.change()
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
            plan.diff.contains("--- a/owned.md\n+++ b/owned.md"),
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
    fn owned_files_nobody_edited_take_the_new_version() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[("owned.md", "v1\n")]);
        let old = rendered(&[("owned.md", "v1\n")]);
        let new = rendered(&[("owned.md", "v2\n")]);
        let plan = plan(dir.path(), &classifier(), Some(&old), &new, &labels()).unwrap();
        let described: Vec<String> = plan.actions.iter().map(Action::describe).collect();
        assert_eq!(described, vec!["updated   owned.md (unedited)"]);
        assert_eq!(plan.diff, "");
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
            plan.diff
                .contains("Template t 1:\n\"a\"\nTemplate t 2:\n\"b\"\nThis workspace:\n\"mine\""),
            "{}",
            plan.diff
        );
    }
}
