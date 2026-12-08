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

fn write_starter(path: &std::path::Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, config::STARTER).with_context(|| format!("couldn't write {}", path.display()))
}
