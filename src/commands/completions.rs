//! `wb completions` and `wb shell-init`: shell setup.

use std::io;

use clap::CommandFactory;

use crate::cli::{Cli, ShellKind};
use crate::shell;

pub fn completions(shell: clap_complete::Shell) {
    let mut command = Cli::command();
    clap_complete::generate(shell, &mut command, "wb", &mut io::stdout());
}

pub fn shell_init(shell: ShellKind) {
    print!("{}", shell::init_script(shell));
}
