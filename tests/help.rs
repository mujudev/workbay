//! The `--help` text of every command, as a snapshot. Review changes with `just snapshots`.
//! The skill's command reference is the same text, and must match it.

mod support;

use support::Env;

/// Every command: the headings of `wb help --all`, each command group (like `wb repo`)
/// before its first subcommand, and `wb help`. Derived, so a new command can't be missed.
fn commands(env: &Env) -> Vec<Vec<String>> {
    let mut commands: Vec<Vec<String>> = Vec::new();
    for line in env.stdout(&env.path(), &["help", "--all"]).lines() {
        let Some(command) = line.strip_prefix("## wb") else {
            continue;
        };
        let words: Vec<String> = command.split_whitespace().map(str::to_owned).collect();
        if words.len() == 2 && !commands.contains(&words[..1].to_vec()) {
            commands.push(words[..1].to_vec());
        }
        commands.push(words);
    }
    commands.push(vec!["help".to_owned()]);
    commands
}

#[test]
fn help_text() {
    let env = Env::new();
    let commands = commands(&env);
    assert!(commands.len() > 30, "{commands:?}");
    let mut all = String::new();
    for command in &commands {
        let output = env
            .wb(&env.path())
            .args(command)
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
fn skill_reference_matches_help_all() {
    let env = Env::new();
    let output = env
        .wb(&env.path())
        .args(["help", "--all"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let reference = support::read(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("skills/workbay/references/commands.md"),
    );
    assert!(
        String::from_utf8(output.stdout).unwrap() == reference,
        "skills/workbay/references/commands.md is out of date: run `just skill-reference`"
    );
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
