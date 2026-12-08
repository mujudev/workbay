//! GitHub, through the `gh` CLI. Only pull request lookups, `wb wt new --pr`, and
//! `wb backup` need it; everything else works without gh.
//!
//! `WORKBAY_GH` overrides the program to run (tests point it at a stub).

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

use crate::process;

fn gh() -> Command {
    let program = env::var_os("WORKBAY_GH").unwrap_or_else(|| OsString::from("gh"));
    Command::new(program)
}

/// Whether `gh` is installed and runs.
pub fn is_available() -> bool {
    process::succeeds(gh().arg("--version")).unwrap_or(false)
}

/// Whether `gh` is logged in to GitHub.
pub fn is_authenticated() -> bool {
    process::succeeds(gh().args(["auth", "status"])).unwrap_or(false)
}

/// The GitHub login of the account `gh` is logged in as.
pub fn login() -> Result<String> {
    let login = process::output(gh().args(["api", "user", "-q", ".login"]))
        .context("couldn't get your GitHub login from gh (is it installed and logged in?)")?;
    Ok(login.trim().to_owned())
}

/// The newest pull request for `branch` in the repo at `dir`, as "#12 OPEN", or "-" if
/// there is none. `None` if gh couldn't answer.
pub fn pull_request(dir: &Path, branch: &str) -> Option<String> {
    let mut cmd = gh();
    cmd.current_dir(dir).args([
        "pr",
        "list",
        "--head",
        branch,
        "--state",
        "all",
        "--json",
        "number,state",
        "-q",
        r##"if length == 0 then "-" else (.[0] | "#\(.number) \(.state)") end"##,
    ]);
    process::output(&mut cmd).ok()
}

/// Checks out pull request `number` in the worktree at `dir`.
pub fn checkout_pull_request(dir: &Path, number: u32) -> Result<()> {
    let mut cmd = gh();
    cmd.current_dir(dir)
        .args(["pr", "checkout", &number.to_string()]);
    process::output(&mut cmd)?;
    Ok(())
}

/// Creates `owner/name` on GitHub from the repo at `source`, adds it as `origin`, and
/// pushes. `visibility` is "private", "internal", or "public".
pub fn create_repo(
    source: &Path,
    full_name: &str,
    visibility: &str,
    description: &str,
) -> Result<()> {
    let mut cmd = gh();
    cmd.args(["repo", "create", full_name])
        .arg(format!("--{visibility}"))
        .arg("--source")
        .arg(source)
        .args(["--remote", "origin", "--push", "--description", description]);
    process::run_visible(&mut cmd)
}
