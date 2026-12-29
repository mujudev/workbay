//! `wb new`: create a document from its type's scaffold, or list the workspace's types.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::cli::NewArgs;
use crate::commands::plan;
use crate::config::{Config, PrefixSource};
use crate::doc_types::{self, DocType};
use crate::workspace::Workspace;
use crate::{json, plans, state, ui, workspace, worktree_files};

pub fn run(args: &NewArgs) -> Result<()> {
    let workspace = Workspace::discover()?;
    if args.list {
        return list(&workspace, args.json);
    }
    let (Some(type_name), Some(title)) = (&args.doc_type, &args.title) else {
        bail!("say which type and title: wb new <type> \"<title>\" (see `wb new --list`)");
    };
    create(&workspace, type_name, title, args.task.as_deref()).map(|_| ())
}

/// Creates a document of type `type_name` titled `title`, prints its path, and returns
/// it relative to the workspace root.
pub fn create(
    workspace: &Workspace,
    type_name: &str,
    title: &str,
    task: Option<&str>,
) -> Result<String> {
    let (types, recorded) = doc_types::for_workspace(&workspace.root)?;
    let Some(doc_type) = types.get(type_name) else {
        let known: Vec<&str> = types.keys().map(String::as_str).collect();
        let hint = if recorded {
            String::new()
        } else {
            format!(
                "; this workspace hasn't recorded its template's types yet, and `wb upgrade` \
                 does (in {}/state.toml)",
                state::DIR_NAME
            )
        };
        bail!(
            "no document type '{type_name}' in this workspace (its types: {}){hint}",
            known.join(", ")
        );
    };
    let title = title.trim();
    let slug = plans::slugify(title);
    if slug.is_empty() {
        bail!("the title needs at least one letter or digit");
    }
    let scaffold = read_scaffold(workspace, type_name, doc_type)?;
    let today = plans::today();
    let text = fill(&scaffold, title, &today, task)
        .with_context(|| format!("couldn't fill in {}", doc_type.scaffold()))?;

    let dir = Path::new(&doc_type.dir);
    workspace::reject_symlinks(&workspace.root, dir)?;
    // Held from reading the directory to creating the file, so documents created at once
    // get different numbers.
    let _lock = plan::lock_notes(workspace)?;
    fs::create_dir_all(workspace.root.join(dir))
        .with_context(|| format!("couldn't create {}", doc_type.dir))?;
    let existing: Vec<String> = fs::read_dir(workspace.root.join(dir))
        .with_context(|| format!("couldn't read {}", doc_type.dir))?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let file_name = doc_types::file_name(doc_type, &slug, &today, &existing);
    let relative = format!("{}/{file_name}", doc_type.dir);
    let path = workspace.root.join(&relative);
    // create_new: never replace a document, even one written a moment ago by someone else.
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::AlreadyExists => bail!("{relative} already exists"),
        Err(err) => return Err(err).with_context(|| format!("couldn't create {relative}")),
    };
    file.write_all(text.as_bytes())
        .with_context(|| format!("couldn't write {relative}"))?;
    ui::note(format_args!("created {relative}"));
    let area = if type_name == doc_types::PLAN {
        "plan"
    } else {
        "notes"
    };
    ui::note(format_args!(
        "commit it once it's filled in: `{}`",
        plans::commit_command(&relative, area, &slug)
    ));
    if type_name == doc_types::PLAN {
        suggest_worktree(workspace, &file_name);
    }
    println!("{}", path.display());
    Ok(relative)
}

/// The step after a new plan: a worktree that it claims. The plan is named by the slug
/// after the date, and the repo when there's only one.
fn suggest_worktree(workspace: &Workspace, file_name: &str) {
    let stem = file_name.trim_end_matches(".md");
    // The short slug only when it names this plan alone; else the whole name.
    let all = plans::load_all(&workspace.root).unwrap_or_default();
    let short = plans::slug_after_date(stem);
    let slug = if plans::resolve(&all, short).is_ok_and(|plan| plan.file_name == file_name) {
        short
    } else {
        stem
    };
    if !plans::is_plain_name(slug) {
        return;
    }
    let repos = workspace.cloned_repos().unwrap_or_default();
    let repo = match repos.as_slice() {
        [only] => only.clone(),
        _ => "<repo>".to_owned(),
    };
    // That command would refuse a new branch without a prefix of your own: say so now.
    let needs_prefix = Config::load().is_ok_and(|config| {
        worktree_files::recorded_prefix(workspace)
            .ok()
            .and_then(|recorded| config.branch_prefix_for(recorded.as_deref()).ok())
            .is_some_and(|prefix| prefix.source == PrefixSource::Workspace)
    });
    let first = if needs_prefix {
        "set your branch prefix (`wb config set branch_prefix <you>`), then "
    } else {
        ""
    };
    // An agent's name is in WORKBAY_AUTHOR; it shouldn't have to work it out.
    let me = std::env::var("WORKBAY_AUTHOR")
        .ok()
        .and_then(|author| plans::clean_author(&author))
        .filter(|author| plans::is_plain_name(author))
        .unwrap_or_else(|| "<your name>".to_owned());
    ui::note(format_args!(
        "next: {first}start it in a worktree with `wb worktree new {repo} <topic> --plan \
         {slug}`, and claim it if you're driving it: `wb plan set {slug} owner={me}`"
    ));
}

/// The workspace's scaffold for the type. Plans fall back to a built-in one, so
/// `wb plan new` works in any workspace.
fn read_scaffold(workspace: &Workspace, type_name: &str, doc_type: &DocType) -> Result<String> {
    let relative = doc_type.scaffold();
    workspace::reject_symlinks(&workspace.root, Path::new(&relative))?;
    match fs::read_to_string(workspace.root.join(&relative)) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == ErrorKind::NotFound && type_name == doc_types::PLAN => {
            Ok(plans::FALLBACK_TEMPLATE.to_owned())
        }
        Err(err) if err.kind() == ErrorKind::NotFound => bail!(
            "the '{type_name}' scaffold {relative} is missing; `wb upgrade` puts the template's \
             back"
        ),
        Err(err) => Err(err).with_context(|| format!("couldn't read {relative}")),
    }
}

/// The scaffold with the title (first `# ` heading, and a `title:` field if it has one),
/// today's date for every `YYYY-MM-DD`, and the task link.
fn fill(scaffold: &str, title: &str, today: &str, task: Option<&str>) -> Result<String> {
    let mut text = plans::instantiate(scaffold, title, today, task);
    if plans::has_field(&text, "title") {
        text = plans::set_field(&text, "title", title)?;
    }
    if let Some(task) = task
        && plans::has_frontmatter(&text)
        && !plans::has_field(&text, "task")
    {
        text = plans::set_field(&text, "task", task)?;
    }
    Ok(text)
}

#[derive(Serialize)]
struct Listed<'a> {
    name: &'a str,
    #[serde(flatten)]
    doc_type: &'a DocType,
    scaffold: String,
}

fn list(workspace: &Workspace, json: bool) -> Result<()> {
    let (types, recorded) = doc_types::for_workspace(&workspace.root)?;
    if json {
        let listed: Vec<Listed<'_>> = types
            .iter()
            .map(|(name, doc_type)| Listed {
                name,
                doc_type,
                scaffold: doc_type.scaffold(),
            })
            .collect();
        return json::print_list("types", &listed);
    }
    let rows: Vec<Vec<String>> = types
        .iter()
        .map(|(name, doc_type)| {
            let mut required = if doc_type.required.is_empty() {
                "-".to_owned()
            } else {
                doc_type.required.join(", ")
            };
            // Strict: `wb doctor --strict` fails on its gaps.
            if doc_type.strict {
                required.push_str(" (strict)");
            }
            vec![
                name.clone(),
                format!("{}/", doc_type.dir),
                required,
                doc_type.description.clone(),
            ]
        })
        .collect();
    anstream::print!(
        "{}",
        ui::table(&["TYPE", "DIRECTORY", "REQUIRED", "DESCRIPTION"], &rows)
    );
    if !recorded {
        ui::note(format_args!(
            "`wb upgrade` records the template's document types in {}/state.toml",
            state::DIR_NAME
        ));
    }
    Ok(())
}
