//! GitHub, through the `gh` CLI. Only pull request lookups (`wb status`, `wb clean`),
//! `wb worktree new --pr`, and `wb backup` need it; everything else works without gh.
//!
//! `WORKBAY_GH` overrides the program to run (tests point it at a stub).

use std::env;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

use crate::process;

fn gh() -> Command {
    let program = env::var_os("WORKBAY_GH").unwrap_or_else(|| OsString::from("gh"));
    Command::new(program)
}

pub fn is_available() -> bool {
    process::succeeds(gh().arg("--version")).unwrap_or(false)
}

/// Whether gh says it's logged in. Asked once per run. It fails when any host's login is
/// bad, so use it to explain a failure, not to predict one.
pub fn is_authenticated() -> bool {
    static AUTHENTICATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AUTHENTICATED.get_or_init(|| process::succeeds(gh().args(["auth", "status"])).unwrap_or(false))
}

pub fn login() -> Result<String> {
    // Asked once per run: it's a network call, and the branch prefix needs it in several
    // places of one command.
    static LOGIN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    LOGIN
        .get_or_init(|| {
            process::output(gh().args(["api", "user", "-q", ".login"]))
                .ok()
                .map(|login| login.trim().to_owned())
        })
        .clone()
        .context("couldn't get your GitHub login from gh (is it installed and logged in?)")
}

/// A branch's newest pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub number: String,
    /// OPEN, CLOSED, or MERGED.
    pub state: String,
    /// The commit the pull request's branch pointed at, when GitHub said.
    pub head: Option<String>,
}

impl PullRequest {
    /// "#12 OPEN", as `wb status` shows it.
    pub fn label(&self) -> String {
        format!("{} {}", self.number, self.state)
    }

    fn parse(answer: &str) -> Option<Self> {
        let mut parts = answer.split_whitespace();
        let number = parts.next().filter(|n| n.starts_with('#'))?;
        let state = parts.next()?;
        Some(Self {
            number: number.to_owned(),
            state: state.to_owned(),
            // Only a full commit ID: it's passed to git later.
            head: parts
                .next()
                .filter(|head| head.len() == 40 && head.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_owned),
        })
    }
}

/// The newest pull request for each of `branches` in the repo at `dir`, `None` for a
/// branch with none, in the same order. One API call for all of them: a call per branch
/// made `wb status` wait on gh once per worktree. `None` overall if gh couldn't answer.
pub fn pull_requests(dir: &Path, branches: &[String]) -> Option<Vec<Option<PullRequest>>> {
    if branches.is_empty() {
        return Some(Vec::new());
    }
    let mut cmd = gh();
    cmd.current_dir(dir)
        .args(["api", "graphql", "-F", "owner={owner}", "-F", "name={repo}"]);
    let mut params = String::from("$owner: String!, $name: String!");
    let mut fields = String::new();
    for (i, branch) in branches.iter().enumerate() {
        let _ = write!(params, ", $b{i}: String!");
        let _ = write!(
            fields,
            " b{i}: pullRequests(headRefName: $b{i}, first: 1, \
             orderBy: {{field: CREATED_AT, direction: DESC}}) {{ nodes {{ number state headRefOid }} }}"
        );
        cmd.arg("-f").arg(format!("b{i}={branch}"));
    }
    cmd.arg("-f")
        .arg(format!(
            "query=query({params}) {{ repository(owner: $owner, name: $name) {{{fields} }} }}"
        ))
        .args([
            "--jq",
            r##".data.repository | to_entries[] | "\(.key) \(.value.nodes[0] | if . == null then "-" else "#\(.number) \(.state) \(.headRefOid)" end)""##,
        ]);
    let text = process::output(&mut cmd).ok()?;
    let mut answers: Vec<Option<String>> = vec![None; branches.len()];
    for line in text.lines() {
        if let Some((key, answer)) = line.split_once(' ')
            && let Some(slot) = key
                .strip_prefix('b')
                .and_then(|i| i.parse::<usize>().ok())
                .and_then(|i| answers.get_mut(i))
        {
            *slot = Some(answer.to_owned());
        }
    }
    answers
        .into_iter()
        .map(|answer| answer.map(|text| PullRequest::parse(&text)))
        .collect()
}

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
