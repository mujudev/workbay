//! `wb`: scaffold and manage multi-repo workspaces for you and your coding agents.

mod cli;
mod commands;
mod config;
mod decision_log;
mod doc_checks;
mod doc_types;
mod git;
mod github;
mod hooks;
mod json;
mod json_merge;
mod manifest;
mod parallel;
mod plan_state;
mod plans;
mod process;
mod records;
mod shell;
mod state;
mod template;
mod ui;
mod workspace;
mod worktree_files;

use std::env;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;

use crate::cli::{Cli, Command};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => code,
        Err(err) => {
            ui::error(&err);
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<ExitCode> {
    if let Some(dir) = &cli.directory {
        env::set_current_dir(dir).with_context(|| format!("can't change to {}", dir.display()))?;
    }
    match &cli.command {
        Command::Init(args) => commands::init::run(args)?,
        Command::Upgrade(args) => commands::upgrade::run(args)?,
        Command::Status(args) => commands::status::run(args)?,
        Command::Brief => commands::brief::run(),
        Command::Sync(args) => commands::sync::run(args)?,
        Command::Repo(command) => commands::repo::run(command)?,
        Command::Worktree(command) => commands::worktree::run(command)?,
        Command::New(args) => commands::new::run(args)?,
        Command::Plan(command) => return commands::plan::run(command),
        Command::Clean(args) => commands::clean::run(args)?,
        Command::Backup(args) => commands::backup::run(args)?,
        Command::Cd(args) => commands::nav::cd(args)?,
        Command::Root => commands::nav::root()?,
        Command::Config(command) => commands::configure::run(command)?,
        Command::Template(command) => commands::templates::run(command)?,
        Command::Doctor(args) => return commands::doctor::run(args),
        Command::Skill(command) => commands::skill::run(command)?,
        Command::Completions(args) => commands::completions::completions(args.shell),
        Command::ShellInit(args) => commands::completions::shell_init(args.shell),
        Command::Help(args) => commands::help::run(args)?,
        Command::External(args) => return commands::external::run(args),
    }
    Ok(ExitCode::SUCCESS)
}
