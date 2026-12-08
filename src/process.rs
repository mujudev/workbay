//! Running external programs (git, gh, hooks) with errors that say what failed and why.

use std::io;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

/// Runs `cmd` and returns its stdout with trailing whitespace removed. Fails with the
/// program's stderr if it exits non-zero.
pub fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("couldn't run `{}`", describe(cmd)))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("`{}` failed: {}", describe(cmd), stderr.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}

/// Runs `cmd` with its output discarded and reports whether it succeeded. Fails only if
/// the program couldn't be started.
pub fn succeeds(cmd: &mut Command) -> Result<bool> {
    let status = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .with_context(|| format!("couldn't run `{}`", describe(cmd)))?;
    Ok(status.success())
}

/// Runs `cmd` so the user sees its progress. Its stdout goes to our stderr, keeping our
/// stdout for data. Fails if it exits non-zero.
pub fn run_visible(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .stdout(Stdio::from(io::stderr()))
        .status()
        .with_context(|| format!("couldn't run `{}`", describe(cmd)))?;
    if !status.success() {
        bail!("`{}` failed ({status})", describe(cmd));
    }
    Ok(())
}

/// A shell-like rendering of `cmd` for messages, including where it ran.
pub fn describe(cmd: &Command) -> String {
    let mut text = cmd.get_program().to_string_lossy().into_owned();
    for arg in cmd.get_args() {
        text.push(' ');
        text.push_str(&arg.to_string_lossy());
    }
    if let Some(dir) = cmd.get_current_dir() {
        text = format!("{text}` in `{}", dir.display());
    }
    text
}
