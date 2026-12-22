//! `--json` output: every command's JSON is an object that starts with `schema_version`.

mod support;

use support::Env;

#[test]
fn every_json_output_starts_with_the_schema_version() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["plan", "new", "Fix login"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success();

    for (args, key) in [
        (&["status", "--json", "--offline"][..], "worktrees"),
        (&["status", "--by-plan", "--json", "--offline"], "plans"),
        (&["repo", "ls", "--json"], "repos"),
        (&["worktree", "ls", "--json"], "worktrees"),
        (&["plan", "ls", "--json"], "plans"),
        (&["plan", "show", "fix-login", "--json"], "log"),
    ] {
        let text = env.stdout(&root, args);
        assert!(
            text.starts_with("{\n  \"schema_version\": 1,\n"),
            "wb {args:?}:\n{text}"
        );
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(
            value[key].is_array(),
            "wb {args:?} has no {key} list:\n{text}"
        );
    }
}
