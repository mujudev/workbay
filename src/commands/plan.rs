//! `wb plan`: create and list plans in `notes/plans/`.

use std::fs;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::cli::PlanCommand;
use crate::workspace::Workspace;
use crate::{plans, ui};

pub fn run(command: &PlanCommand) -> Result<()> {
    let workspace = Workspace::discover()?;
    match command {
        PlanCommand::New { title, task } => new(&workspace, title, task.as_deref()),
        PlanCommand::List { all, json } => list(&workspace, *all, *json),
    }
}

fn new(workspace: &Workspace, title: &str, task: Option<&str>) -> Result<()> {
    let slug = plans::slugify(title);
    if slug.is_empty() {
        bail!("the plan title needs at least one letter or digit");
    }
    let today = jiff::ZonedDateTime::now().date().to_string();
    let dir = workspace.plans_dir();
    fs::create_dir_all(&dir)?;
    let file_name = format!("{today}-{slug}.md");
    let path = dir.join(&file_name);
    if path.exists() {
        bail!("notes/plans/{file_name} already exists");
    }
    let template = fs::read_to_string(dir.join(plans::TEMPLATE_FILE))
        .unwrap_or_else(|_| plans::FALLBACK_TEMPLATE.to_owned());
    let text = plans::instantiate(&template, title.trim(), &today, task);
    fs::write(&path, text).with_context(|| format!("couldn't write {}", path.display()))?;
    ui::note(format_args!("created notes/plans/{file_name}"));
    println!("{}", path.display());
    Ok(())
}

#[derive(Serialize)]
struct Listed<'a> {
    path: String,
    title: &'a str,
    #[serde(flatten)]
    meta: &'a plans::Meta,
    problem: Option<&'a str>,
}

fn list(workspace: &Workspace, all: bool, json: bool) -> Result<()> {
    let plans = plans::load_all(&workspace.plans_dir())?;
    let shown: Vec<&plans::Plan> = plans.iter().filter(|plan| all || plan.is_open()).collect();
    if json {
        let listed: Vec<Listed<'_>> = shown
            .iter()
            .map(|plan| Listed {
                path: format!("notes/plans/{}", plan.file_name),
                title: &plan.title,
                meta: &plan.meta,
                problem: plan.problem.as_deref(),
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&listed)?);
        return Ok(());
    }
    if shown.is_empty() {
        if all {
            ui::note("no plans yet; create one with `wb plan new \"<title>\"`");
        } else {
            ui::note("no open plans (`--all` includes done and abandoned ones)");
        }
        return Ok(());
    }
    let rows: Vec<Vec<String>> = shown
        .iter()
        .map(|plan| {
            vec![
                plan.file_name.clone(),
                plan.status().to_owned(),
                plan.meta.updated.clone().unwrap_or_else(|| "?".to_owned()),
                plan.title.clone(),
            ]
        })
        .collect();
    anstream::print!(
        "{}",
        ui::table(&["PLAN", "STATUS", "UPDATED", "TITLE"], &rows)
    );
    for plan in shown {
        if let Some(problem) = &plan.problem {
            ui::warn(format_args!("notes/plans/{}: {problem}", plan.file_name));
        }
    }
    Ok(())
}
