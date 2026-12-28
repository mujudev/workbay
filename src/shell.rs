//! Shell integration. A program can't change its parent shell's directory, so
//! `wb shell-init` prints a small `wb` shell function that runs the real binary with
//! `WORKBAY_CD_FILE` set. A command that wants to move you (`wb init`, `wb worktree new`,
//! `wb cd`) writes the target directory to that file, and the function `cd`s there.

use std::path::Path;
use std::{env, fs};

use anyhow::{Context, Result};

use crate::cli::ShellKind;

const CD_FILE_VAR: &str = "WORKBAY_CD_FILE";

/// The line that turns on shell integration, and the file it goes in, for the shell in
/// `$SHELL` (zsh when it can't tell).
pub fn setup_line() -> String {
    let shell = env::var("SHELL").unwrap_or_default();
    let name = Path::new(&shell)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.as_str() {
        "fish" => "`wb shell-init fish | source` to ~/.config/fish/config.fish".to_owned(),
        "bash" => "`eval \"$(wb shell-init bash)\"` to ~/.bashrc".to_owned(),
        _ => "`eval \"$(wb shell-init zsh)\"` to ~/.zshrc".to_owned(),
    }
}

/// `word` as one shell word: as is when it's plain, single-quoted otherwise. For the
/// commands wb suggests, which can hold workspace content (file names), which is
/// untrusted.
pub fn word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@+=%,".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

const POSIX_INIT: &str = r#"# workbay shell integration. Add to your shell's rc file:
#   eval "$(wb shell-init SHELL)"
wb() {
  local wb_cd_file wb_status
  wb_cd_file="$(mktemp "${TMPDIR:-/tmp}/wb-cd.XXXXXX")" || { command wb "$@"; return; }
  WORKBAY_CD_FILE="$wb_cd_file" command wb "$@"
  wb_status=$?
  if [ -s "$wb_cd_file" ]; then
    cd -- "$(cat "$wb_cd_file")" || wb_status=$?
  fi
  rm -f -- "$wb_cd_file"
  return "$wb_status"
}
"#;

const FISH_INIT: &str = r"# workbay shell integration. Add to ~/.config/fish/config.fish:
#   wb shell-init fish | source
function wb
    set -l wb_cd_file (mktemp)
    or begin
        command wb $argv
        return
    end
    WORKBAY_CD_FILE=$wb_cd_file command wb $argv
    set -l wb_status $status
    if test -s $wb_cd_file
        cd (cat $wb_cd_file)
    end
    rm -f $wb_cd_file
    return $wb_status
end
";

pub fn init_script(shell: ShellKind) -> String {
    match shell {
        ShellKind::Bash => POSIX_INIT.replace("SHELL", "bash"),
        ShellKind::Zsh => POSIX_INIT.replace("SHELL", "zsh"),
        ShellKind::Fish => FISH_INIT.to_owned(),
    }
}

/// Whether wb is running under the shell integration.
pub fn is_active() -> bool {
    env::var_os(CD_FILE_VAR).is_some()
}

/// Asks the shell integration to change to `dir` once wb exits. Returns false when the
/// integration isn't active.
pub fn request_cd(dir: &Path) -> Result<bool> {
    let Some(file) = env::var_os(CD_FILE_VAR) else {
        return Ok(false);
    };
    fs::write(&file, dir.as_os_str().as_encoded_bytes())
        .with_context(|| format!("couldn't write {CD_FILE_VAR}"))?;
    Ok(true)
}
