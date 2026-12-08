//! Lifecycle hooks: shell commands from your config that run after workbay creates
//! something (`[hooks]` in the config).

use std::path::Path;
use std::process::Command;

use crate::{process, ui};

/// Runs each hook command with `sh -c` in `dir`, with `vars` in its environment.
/// A failing hook is reported but doesn't undo or fail what came before it.
pub fn run(kind: &str, commands: &[String], dir: &Path, vars: &[(&str, String)]) {
    for command in commands {
        ui::note(format_args!("running {kind} hook: {command}"));
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(command).current_dir(dir);
        for (key, value) in vars {
            cmd.env(key, value);
        }
        if let Err(err) = process::run_visible(&mut cmd) {
            ui::warn(format_args!("{kind} hook failed: {err:#}"));
        }
    }
}
