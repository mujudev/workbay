//! Plugins: `wb <name> [args]` runs `wb-<name> [args]` from your PATH, the way git and
//! cargo run their external subcommands. Plugins get `WORKBAY_ROOT` (when run inside a
//! workspace) and `WORKBAY_VERSION` in their environment.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

use anyhow::{Context, Result, bail};

use crate::workspace;

const PREFIX: &str = "wb-";

pub fn run(args: &[OsString]) -> Result<ExitCode> {
    let (name, rest) = args.split_first().context("missing command")?;
    let name = name.to_string_lossy();
    let program = format!("{PREFIX}{name}");
    let Some(path) = find_on_path(&program) else {
        match suggestion(&name) {
            Some(suggested) => bail!(
                "unknown command '{name}' (and no `{program}` on your PATH); did you mean \
                 {suggested}? See `wb --help`"
            ),
            None => {
                bail!("unknown command '{name}' (and no `{program}` on your PATH); see `wb --help`")
            }
        }
    };
    let mut cmd = Command::new(&path);
    cmd.args(rest)
        .env("WORKBAY_VERSION", env!("CARGO_PKG_VERSION"));
    if let Some(root) = workspace::find_root(&env::current_dir()?) {
        cmd.env("WORKBAY_ROOT", root);
    }
    let status = cmd
        .status()
        .with_context(|| format!("couldn't run {}", path.display()))?;
    let code = status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1);
    Ok(ExitCode::from(code))
}

/// What a mistyped command probably meant: a command a typo or two away (`statsu`), or
/// a subcommand typed on its own (`add`, which is `wb repo add` or `wb worktree add`).
fn suggestion(name: &str) -> Option<String> {
    use clap::CommandFactory as _;

    let cli = crate::cli::Cli::command();
    let names = |command: &clap::Command| -> Vec<String> {
        std::iter::once(command.get_name().to_owned())
            .chain(command.get_all_aliases().map(str::to_owned))
            .collect()
    };
    // A subcommand typed on its own first: `add` is far more likely `wb repo add` than a
    // typo of `wb cd`.
    let nested: Vec<String> = cli
        .get_subcommands()
        .flat_map(|group| {
            group
                .get_subcommands()
                .filter(|sub| names(sub).iter().any(|known| known == name))
                // By its own name: an alias can be hidden (`wb worktree add` is `new`).
                .map(move |sub| format!("`wb {} {}`", group.get_name(), sub.get_name()))
        })
        .collect();
    if !nested.is_empty() {
        return Some(nested.join(" or "));
    }
    // Short names need a closer match, or everything suggests something.
    let limit = if name.chars().count() <= 4 { 1 } else { 2 };
    cli.get_subcommands()
        .filter(|command| !command.is_hide_set())
        .filter_map(|command| {
            let distance = names(command)
                .iter()
                .map(|known| crate::ui::distance(name, known))
                .min()?;
            (distance <= limit).then(|| (distance, command.get_name().to_owned()))
        })
        .min()
        .map(|(_, command)| format!("`wb {command}`"))
}

pub fn find_on_path(program: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    env::split_paths(&paths)
        .map(|dir| dir.join(program))
        .find(|path| is_executable(path))
}

/// Names of the plugins on PATH (without the `wb-` prefix).
pub fn plugins() -> Vec<String> {
    let mut names = BTreeSet::new();
    let Some(paths) = env::var_os("PATH") else {
        return Vec::new();
    };
    for dir in env::split_paths(&paths) {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if let Some(name) = file_name.strip_prefix(PREFIX)
                && !name.is_empty()
                && is_executable(&entry.path())
            {
                names.insert(name.to_owned());
            }
        }
    }
    names.into_iter().collect()
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;

    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}
