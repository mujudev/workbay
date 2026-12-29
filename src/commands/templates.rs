//! `wb template`: list, inspect, and customize templates.

use std::fs;

use anyhow::{Result, bail};

use crate::cli::TemplateCommand;
use crate::commands::vars;
use crate::template::{Source, Template};
use crate::{config, template, ui};

pub fn run(command: &TemplateCommand) -> Result<()> {
    match command {
        TemplateCommand::List => list(),
        TemplateCommand::Show { name } => show(name),
        TemplateCommand::New { name, from } => new(name, from),
        TemplateCommand::Eject {
            name,
            as_name,
            force,
        } => eject(name, as_name.as_deref(), *force),
    }
}

fn list() -> Result<()> {
    let rows: Vec<Vec<String>> = template::list()?
        .into_iter()
        .map(|info| vec![info.name, info.source.describe(), info.description])
        .collect();
    anstream::print!("{}", ui::table(&["NAME", "SOURCE", "DESCRIPTION"], &rows));
    Ok(())
}

fn show(name: &str) -> Result<()> {
    let template = Template::load(name)?;
    ui::heading(format_args!(
        "{} ({})",
        template.name,
        template.source.describe()
    ));
    if !template.description.is_empty() {
        println!("{}", template.description);
    }
    if !template.ancestors.is_empty() {
        println!("inherits from: {}", template.ancestors.join(" <- "));
    }
    println!();
    ui::heading("Layers");
    if template.layers.is_empty() {
        println!("  none");
    }
    for (layer, info) in &template.layers {
        let default = if template.default_layers.contains(layer) {
            " (default)"
        } else {
            ""
        };
        println!("  {layer}{default}: {}", info.description);
    }
    println!();
    ui::heading("Document types");
    for (name, doc_type) in &template.types {
        println!("  {name}: {}/  {}", doc_type.dir, doc_type.description);
    }
    let scaffolds = template.classifier()?.scaffolds().join(", ");
    println!();
    ui::heading("Upgrade rules");
    let rules = &template.rules;
    for (kind, patterns) in [
        ("managed", &rules.managed),
        ("merge", &rules.merge),
        ("init_only", &rules.init_only),
    ] {
        let list = if patterns.is_empty() {
            "-".to_owned()
        } else {
            patterns.join(", ")
        };
        println!("  {kind}: {list}");
    }
    if !scaffolds.is_empty() {
        println!("  managed unless a rule above matches (document type scaffolds): {scaffolds}");
    }
    println!("  everything else: owned by the workspace");
    println!();
    let (base, layers) = template.output_paths()?;
    ui::heading("Files");
    let from = |path: &str, layer: Option<&str>, worktree: bool| {
        origin_note(&template, template.origin(path, layer, worktree))
    };
    for path in base {
        println!("  {path}{}", from(&path, None, false));
    }
    for (layer, paths) in layers {
        for path in paths {
            println!("  {path}  [{layer}]{}", from(&path, Some(&layer), false));
        }
    }
    let (base, layers) = template.worktree_output_paths()?;
    for path in base {
        println!("  {path}  [worktree]{}", from(&path, None, true));
    }
    for (layer, paths) in layers {
        for path in paths {
            println!(
                "  {path}  [worktree, {layer}]{}",
                from(&path, Some(&layer), true)
            );
        }
    }
    Ok(())
}

/// "  (from default)", for a template that inherits: whose file it is, and whether its
/// own file replaces one an ancestor has.
fn origin_note(template: &Template, origin: Option<&template::Origin>) -> String {
    let Some(origin) = origin.filter(|_| !template.ancestors.is_empty()) else {
        return String::new();
    };
    match &origin.overrides {
        _ if !origin.own => format!("  (from {})", origin.from),
        Some(ancestor) => format!("  (own, overrides {ancestor})"),
        None => "  (own)".to_owned(),
    }
}

fn new(name: &str, from: &str) -> Result<()> {
    vars::validate_name("template", name)?;
    let dest = config::templates_dir()?.join(name);
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    template::create_child(name, from, &dest)?;
    ui::note(format_args!(
        "created template '{name}' (inherits from '{from}'); add files under files/ or layers/<layer>/"
    ));
    println!("{}", dest.display());
    Ok(())
}

fn eject(name: &str, as_name: Option<&str>, force: bool) -> Result<()> {
    let target_name = as_name.unwrap_or(name);
    vars::validate_name("template", target_name)?;
    let source = Template::load(name)?.source;
    let dest = config::templates_dir()?.join(target_name);
    if source == Source::User(dest.clone()) {
        bail!(
            "'{name}' already lives at {}; pass --as <new-name> to copy it",
            dest.display()
        );
    }
    if dest.exists() {
        if !force {
            bail!(
                "{} already exists; pass --force to replace it",
                dest.display()
            );
        }
        fs::remove_dir_all(&dest)?;
    }
    template::eject(name, &dest)?;
    ui::note(format_args!(
        "copied template '{name}' to {}",
        dest.display()
    ));
    if target_name == name && source == Source::Builtin {
        ui::note(format_args!(
            "your copy now replaces the built-in '{name}', so you won't get its updates; delete {} to go back",
            dest.display()
        ));
    }
    println!("{}", dest.display());
    Ok(())
}
