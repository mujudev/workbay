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
    &["help"],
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

#[test]
fn help_command_matches_help_flag() {
    let env = Env::new();
    let flag = env
        .wb(&env.path())
        .args(["worktree", "new", "--help"])
        .output()
        .unwrap();
    let command = env
        .wb(&env.path())
        .args(["help", "wt", "new"])
        .output()
        .unwrap();
    assert!(command.status.success());
    assert_eq!(command.stdout, flag.stdout);
}

#[test]
fn help_for_an_unknown_command_fails() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["help", "nope"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("there's no `wb nope` command"));
}
