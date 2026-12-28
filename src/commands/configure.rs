//! `wb config`: show and edit your workbay config.

use std::process::Command;
use std::{env, fs};

use anyhow::{Context, Result, bail};

use crate::cli::ConfigCommand;
use crate::config::Config;
use crate::{config, process, ui};

pub fn run(command: &ConfigCommand) -> Result<()> {
    match command {
        ConfigCommand::Path => {
            println!("{}", config::path()?.display());
            Ok(())
        }
        ConfigCommand::Show => show(),
        ConfigCommand::Edit => edit(),
        ConfigCommand::Set { key, value } => set(key, value),
        ConfigCommand::Init { force } => init(*force),
    }
}

fn show() -> Result<()> {
    let path = config::path()?;
    let config = Config::load()?;
    let source = if path.exists() {
        format!("{} plus defaults", path.display())
    } else {
        "defaults; no config file".to_owned()
    };
    println!("# Effective config ({source})\n");
    print!(
        "{}",
        toml::to_string_pretty(&config).context("couldn't serialize the config")?
    );
    Ok(())
}

fn init(force: bool) -> Result<()> {
    let path = config::path()?;
    if path.exists() && !force {
        bail!(
            "{} already exists; pass --force to overwrite it",
            path.display()
        );
    }
    write_starter(&path)?;
    ui::note(format_args!("wrote a starter config to {}", path.display()));
    println!("{}", path.display());
    Ok(())
}

fn edit() -> Result<()> {
    let path = config::path()?;
    if !path.exists() {
        write_starter(&path)?;
    }
    let editor = env::var("VISUAL")
        .or_else(|_| env::var("EDITOR"))
        .ok()
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| "vi".to_owned());
    // Through the shell, so editors with arguments ("code --wait") work.
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("sh")
        .arg(&path);
    process::run_visible(&mut cmd)?;
    if let Err(err) = Config::load() {
        ui::warn(format_args!("{err:#}"));
    }
    Ok(())
}

/// The settings `wb config set` changes: plain strings at the top level.
const SETTABLE: [&str; 2] = ["branch_prefix", "template"];

fn set(key: &str, value: &str) -> Result<()> {
    if !SETTABLE.contains(&key) {
        bail!(
            "`wb config set` takes {}; edit other settings with `wb config edit`",
            SETTABLE.join(", ")
        );
    }
    let path = config::path()?;
    if !path.exists() {
        write_starter(&path)?;
    }
    let before =
        fs::read_to_string(&path).with_context(|| format!("couldn't read {}", path.display()))?;
    let mut doc: toml_edit::DocumentMut = before.parse().with_context(|| {
        format!(
            "{} isn't valid TOML; fix it with `wb config edit`",
            path.display()
        )
    })?;
    // Empty means "use the default" for the template (an empty name isn't one).
    if key == "template" && value.is_empty() {
        doc.remove(key);
    } else {
        doc[key] = toml_edit::value(value);
    }
    fs::write(&path, doc.to_string())
        .with_context(|| format!("couldn't write {}", path.display()))?;
    // A value the config rejects (a prefix git can't use, say) puts the file back.
    let check = Config::load().and_then(|config| match key {
        "branch_prefix" => config::validate_branch_prefix(value).map(|()| config),
        "template" => crate::template::Template::load(&config.template).map(|_| config),
        _ => Ok(config),
    });
    if let Err(err) = check {
        fs::write(&path, before).with_context(|| format!("couldn't restore {}", path.display()))?;
        return Err(err.context(format!("didn't set {key}")));
    }
    ui::note(format_args!("set {key} = {value:?} in {}", path.display()));
    Ok(())
}

fn write_starter(path: &std::path::Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, config::STARTER).with_context(|| format!("couldn't write {}", path.display()))
}
