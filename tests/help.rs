//! The `--help` text of every command, as a snapshot. Review changes with `just snapshots`.

mod support;

use support::Env;

const COMMANDS: &[&[&str]] = &[
    &[],
    &["init"],
    &["upgrade"],
    &["status"],
    &["brief"],
    &["sync"],
    &["repo", "add"],
    &["repo", "ls"],
    &["repo", "rm"],
    &["worktree", "new"],
    &["worktree", "rm"],
    &["worktree", "ls"],
    &["plan", "new"],
    &["plan", "ls"],
    &["backup"],
    &["cd"],
    &["root"],
    &["config", "path"],
    &["config", "show"],
    &["config", "edit"],
    &["config", "init"],
    &["template"],
    &["template", "show"],
    &["template", "new"],
    &["template", "eject"],
    &["doctor"],
    &["completions"],
    &["shell-init"],
];

#[test]
fn help_text() {
    let env = Env::new();
    let mut all = String::new();
    for command in COMMANDS {
        let output = env
            .wb(&env.path())
            .args(*command)
            .arg("--help")
            .output()
            .unwrap();
        assert!(output.status.success(), "wb {command:?} --help failed");
        all.push_str(&format!("$ wb {} --help\n", command.join(" ")).replace("wb  --", "wb --"));
        all.push_str(&String::from_utf8(output.stdout).unwrap());
        all.push('\n');
    }
    insta::assert_snapshot!(all);
}
