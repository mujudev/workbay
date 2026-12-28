//! `wb init`: create a workspace from a template.

use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result, bail};

use crate::cli::InitArgs;
use crate::commands::{backup, skill, vars};
use crate::config::{Config, PrefixSource};
use crate::state::State;
use crate::template::Template;
use crate::workspace::Workspace;
use crate::{git, github, hooks, manifest, shell, state, ui};

pub fn run(args: &InitArgs) -> Result<()> {
    let config = Config::load()?;
    let (root, name) = target(args.name.as_deref())?;

    let template_name = args.template.as_deref().unwrap_or(&config.template);
    let template = Template::load(template_name)?;
    let layers = template.choose_layers(config.layers.as_deref(), &args.with, &args.without)?;
    let mut template_vars = config.vars.clone();
    template_vars.insert("name".to_owned(), toml::Value::from(name.as_str()));
    template_vars.insert(
        "branch_prefix".to_owned(),
        toml::Value::from(config.resolve_branch_prefix()?),
    );
    vars::apply_overrides(&mut template_vars, &args.vars)?;
    vars::validate_builtin(&template_vars)?;
    let rendered = template.render(&layers, &template_vars)?;
    // No prefix from anywhere (as opposed to one set to "" on purpose).
    let prefixless = config
        .branch_prefix_for(None)
        .is_ok_and(|prefix| prefix.source == PrefixSource::None);

    fs::create_dir_all(&root).with_context(|| format!("couldn't create {}", root.display()))?;
    let mut written: Vec<String> = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    for (path, contents) in &rendered.files {
        let target = root.join(path);
        if target.exists() {
            kept.push(path.clone());
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, contents)
            .with_context(|| format!("couldn't write {}", target.display()))?;
        written.push(path.clone());
    }
    manifest::create(
        &root.join(manifest::FILE_NAME),
        &name,
        &template.name,
        &layers,
    )?;
    let state = State {
        workbay_version: env!("CARGO_PKG_VERSION").to_owned(),
        template: template.name.clone(),
        layers: layers.clone(),
        vars: template_vars,
        types: template.types.clone(),
    };
    state.save(&root)?;
    state::write_baseline(&root, &rendered)?;

    let layer_text = if layers.is_empty() {
        "no layers".to_owned()
    } else {
        format!("layers: {}", layers.join(", "))
    };
    ui::note(format_args!(
        "created workspace {} (template {}, {layer_text})",
        root.display(),
        template.name
    ));
    if !kept.is_empty() {
        ui::note(format_args!(
            "kept {} as they were: {}",
            ui::count(kept.len(), "existing file", "existing files"),
            kept.join(", ")
        ));
    }

    if !args.no_git {
        commit_scaffold(&root, &written);
    }
    hooks::run(
        "post_init",
        &config.hooks.post_init,
        &root,
        &[
            ("WORKBAY_ROOT", root.display().to_string()),
            ("WORKBAY_NAME", name.clone()),
        ],
    );
    if args.backup {
        let workspace = Workspace::open(&root)?;
        if let Err(err) = backup::push_or_create(&workspace, &config, None) {
            ui::warn(format_args!("couldn't back up the workspace: {err:#}"));
            ui::note("run `wb backup` in the workspace to retry");
        }
    }

    println!("{}", root.display());
    let moved = args.name.is_some() && shell::request_cd(&root)?;
    next_steps(&name, args.name.is_some() && !moved, prefixless);
    Ok(())
}

/// What to do after `wb init`, fitted to this machine: no prefix, no gh, no skill yet.
fn next_steps(name: &str, cd: bool, prefixless: bool) {
    let mut steps: Vec<(String, String)> = Vec::new();
    if cd {
        steps.push((format!("cd {name}"), String::new()));
    }
    steps.push((
        "wb repo add <url> --why \"...\"".to_owned(),
        "clone the repos you need".to_owned(),
    ));
    steps.push((
        "wb plan new \"<title>\"".to_owned(),
        "start a task with its plan; it prints the worktree command".to_owned(),
    ));
    if skill::installed().is_empty() {
        steps.push((
            "wb skill install".to_owned(),
            "teach your coding agents to use wb".to_owned(),
        ));
    }
    if prefixless {
        steps.push((
            "wb config edit".to_owned(),
            "set `branch_prefix`, so your branches are <you>/<topic>".to_owned(),
        ));
    }
    if !github::is_available() {
        steps.push((
            "wb doctor".to_owned(),
            "gh isn't installed: PR status and `wb backup` need it".to_owned(),
        ));
    } else if !github::is_authenticated() {
        steps.push((
            "gh auth login".to_owned(),
            "gh isn't logged in: PR status and `wb backup` need it".to_owned(),
        ));
    }
    ui::note("next steps:");
    let width = steps
        .iter()
        .map(|(command, _)| command.len())
        .max()
        .unwrap_or(0);
    for (command, why) in steps {
        let line = format!("  {command:<width$}   {why}");
        anstream::eprintln!("{}", line.trim_end());
    }
}

/// The new workspace's root directory and name: `./NAME`, or the current directory.
fn target(name: Option<&str>) -> Result<(PathBuf, String)> {
    let cwd = env::current_dir()?;
    let (root, name) = if let Some(name) = name {
        vars::validate_name("workspace", name)?;
        let root = cwd.join(name);
        if root.exists() && !is_empty_dir(&root)? {
            bail!("{} already exists and isn't empty", root.display());
        }
        (root, name.to_owned())
    } else {
        let name = cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .context("can't name a workspace at the filesystem root")?;
        vars::validate_name("workspace", &name).context(
            "the current directory's name can't be a workspace name; pass one: `wb init <name>`",
        )?;
        (cwd.clone(), name)
    };
    if root.join(manifest::FILE_NAME).exists() {
        bail!(
            "{} is already a workspace; run `wb upgrade` to update it",
            root.display()
        );
    }
    Ok((root, name))
}

fn is_empty_dir(path: &Path) -> Result<bool> {
    if !path.is_dir() {
        return Ok(false);
    }
    Ok(fs::read_dir(path)?.next().is_none())
}

/// `git init` (if needed) and commit exactly the files workbay created. Problems are
/// warnings: the workspace is usable without the commit.
fn commit_scaffold(root: &Path, written: &[String]) {
    let result = (|| -> Result<()> {
        if !root.join(".git").exists() {
            git::init(root)?;
        }
        let mut paths: Vec<String> = written.to_vec();
        paths.push(manifest::FILE_NAME.to_owned());
        paths.push(state::DIR_NAME.to_owned());
        git::add(root, &paths)?;
        let message = format!(
            "workspace: scaffold with workbay {}",
            env!("CARGO_PKG_VERSION")
        );
        git::commit(root, &message, &paths)
    })();
    if let Err(err) = result {
        ui::warn(format_args!("couldn't make the first commit: {err:#}"));
        ui::note(
            "the workspace is ready otherwise; check `git config user.email` and commit by hand",
        );
    }
}
