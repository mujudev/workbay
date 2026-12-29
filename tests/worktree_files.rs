//! Worktree files: files that template layers put into each worktree, so a session that
//! starts inside a worktree still finds the workspace's rules.

mod support;

use std::fs;

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

#[test]
fn the_claude_layer_points_worktree_sessions_at_the_workspace() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login"])
        .assert()
        .success()
        // From the workspace root: the root has a .claude/ of its own.
        .stderr(contains("wrote worktrees/app/fix-login/CLAUDE.local.md"));
    let worktree = root.join("worktrees/app/fix-login");

    let pointer = read(&worktree.join("CLAUDE.local.md"));
    for expected in [
        format!("{}/AGENTS.md", root.display()),
        "wb brief".to_owned(),
        "tester/fix-login".to_owned(),
        // Worktree sessions read the part of AGENTS.md written for them first.
        "\"In a worktree\"".to_owned(),
    ] {
        assert!(
            pointer.contains(&expected),
            "no {expected:?} in:\n{pointer}"
        );
    }
    let agents = read(&root.join("AGENTS.md"));
    let section = agents
        .split("\n## In a worktree\n")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .unwrap_or_else(|| panic!("no In a worktree section in:\n{agents}"));
    // The rules that keep parallel worktree sessions apart apply there too.
    for needed in ["Working in repos", "Committing workspace changes", "Tools"] {
        assert!(section.contains(needed), "no {needed} in:\n{section}");
    }
    // An `@` import outside the project needs approval in Claude Code.
    assert!(!pointer.contains('@'), "{pointer}");
    let settings: serde_json::Value =
        serde_json::from_str(&read(&worktree.join(".claude/settings.local.json"))).unwrap();
    assert_eq!(settings["env"]["WORKBAY_AUTHOR"], "claude");
    let hook = settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(hook.contains("wb brief"), "{hook}");

    // The files are hidden from the repo: nothing to commit, nothing that blocks removal.
    assert_eq!(env.git(&worktree, &["status", "--porcelain"]), "");
    let exclude = read(&root.join("repos/app/.git/info/exclude"));
    assert!(exclude.contains("/CLAUDE.local.md\n"), "{exclude}");
    assert!(
        exclude.contains("/.claude/settings.local.json\n"),
        "{exclude}"
    );
    let rows = env.json(&root, &["status", "--json", "--offline"])["worktrees"].clone();
    assert_eq!(rows[1]["changes"], 0, "{rows}");
    env.wb(&root)
        .args(["worktree", "rm", "app", "fix-login"])
        .assert()
        .success();
    assert!(!worktree.exists());
    // Nor does workbay keep its record of what it wrote there.
    assert!(
        !root
            .join("repos/app/.git/workbay/worktree-files/fix-login")
            .exists()
    );
}

#[test]
fn without_the_claude_layer_worktrees_get_no_files() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &["--without", "claude"]);
    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success()
        .stderr(contains("wrote").not());
    let worktree = root.join("worktrees/app/topic");
    assert!(!worktree.join("CLAUDE.local.md").exists());
    assert!(!worktree.join(".claude").exists());
}

#[test]
fn a_file_the_repo_tracks_is_never_overwritten() {
    let env = Env::new();
    let upstream = env.upstream("app");
    // Give the upstream repo its own CLAUDE.local.md.
    let source = env.path().join("app-src");
    fs::write(source.join("CLAUDE.local.md"), "the repo's own\n").unwrap();
    env.git(&source, &["add", "CLAUDE.local.md"]);
    env.git(&source, &["commit", "-qm", "local"]);
    env.git(&source, &["push", "-q", upstream.to_str().unwrap(), "main"]);
    let root = env.workspace_with_repo(&upstream, &[]);

    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success()
        .stderr(contains(
            "didn't write worktrees/app/topic/CLAUDE.local.md: the repo tracks it",
        ));
    let worktree = root.join("worktrees/app/topic");
    assert_eq!(read(&worktree.join("CLAUDE.local.md")), "the repo's own\n");
    assert!(worktree.join(".claude/settings.local.json").exists());
    assert_eq!(env.git(&worktree, &["status", "--porcelain"]), "");
}

#[test]
fn upgrade_adds_worktree_files_to_existing_worktrees() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/topic");
    // As if the worktree predates worktree files.
    fs::remove_file(worktree.join("CLAUDE.local.md")).unwrap();
    fs::remove_dir_all(worktree.join(".claude")).unwrap();

    env.wb(&root)
        .args(["upgrade", "--dry-run"])
        .assert()
        .success()
        .stdout(contains("worktrees/app/topic/CLAUDE.local.md"));
    assert!(!worktree.join("CLAUDE.local.md").exists());

    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("worktrees/app/topic/CLAUDE.local.md"));
    assert!(worktree.join("CLAUDE.local.md").exists());
    assert!(worktree.join(".claude/settings.local.json").exists());
    assert_eq!(env.git(&worktree, &["status", "--porcelain"]), "");
}

#[test]
fn custom_templates_add_worktree_files_with_worktree_variables() {
    let env = Env::new();
    let mine = env.config_dir().join("templates/mine");
    fs::create_dir_all(mine.join("worktree/files")).unwrap();
    fs::write(
        mine.join("template.toml"),
        "description = \"mine\"\nextends = \"default\"\n",
    )
    .unwrap();
    fs::write(
        mine.join("worktree/files/WORKSPACE.txt.jinja"),
        "{{ name }}: {{ repo }} on {{ branch }} at {{ worktree }}\n",
    )
    .unwrap();
    let root = env.workspace_with_repo(
        &env.upstream("app"),
        &["--template", "mine", "--without", "claude"],
    );
    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success();
    assert_eq!(
        read(&root.join("worktrees/app/topic/WORKSPACE.txt")),
        "demo: app on tester/topic at worktrees/app/topic\n"
    );
    env.wb(&root)
        .args(["template", "show", "mine"])
        .assert()
        .success()
        .stdout(
            contains("WORKSPACE.txt  [worktree]")
                .and(contains("CLAUDE.local.md  [worktree, claude]")),
        );
}

#[test]
fn worktree_files_never_go_through_symlinks() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let upstream = env.upstream("app");
    // The upstream repo tracks `.claude` as a symlink to somewhere else.
    let source = env.path().join("app-src");
    let outside = env.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    symlink(&outside, source.join(".claude")).unwrap();
    env.git(&source, &["add", ".claude"]);
    env.git(&source, &["commit", "-qm", "link"]);
    env.git(&source, &["push", "-q", upstream.to_str().unwrap(), "main"]);
    let root = env.workspace_with_repo(&upstream, &[]);

    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success()
        .stderr(contains(
            "didn't write worktrees/app/topic/.claude/settings.local.json",
        ));
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
}

#[test]
fn upgrade_keeps_what_tools_and_people_changed_in_worktree_files() {
    let env = Env::new();
    let mine = env.config_dir().join("templates/mine");
    fs::create_dir_all(&mine).unwrap();
    fs::write(
        mine.join("template.toml"),
        "description = \"mine\"\nextends = \"default\"\n",
    )
    .unwrap();
    let root = env.workspace_with_repo(&env.upstream("app"), &["--template", "mine"]);
    for name in ["edited", "untouched"] {
        env.wb(&root)
            .args(["worktree", "new", "app", name])
            .assert()
            .success();
    }
    let edited = root.join("worktrees/app/edited");
    // Claude Code saves "don't ask again" approvals here, and a person edits the pointer.
    let settings_path = edited.join(".claude/settings.local.json");
    let mut settings: serde_json::Value = serde_json::from_str(&read(&settings_path)).unwrap();
    settings["permissions"] = serde_json::json!({"allow": ["Bash(npm test)"]});
    fs::write(
        &settings_path,
        serde_json::to_string_pretty(&settings).unwrap(),
    )
    .unwrap();
    fs::write(edited.join("CLAUDE.local.md"), "my own notes\n").unwrap();

    // The template changes both files.
    let layer = mine.join("worktree/layers/claude");
    fs::create_dir_all(layer.join("dot_claude")).unwrap();
    fs::write(layer.join("CLAUDE.local.md"), "the new pointer\n").unwrap();
    fs::write(
        layer.join("dot_claude/settings.local.json"),
        r#"{"env": {"WORKBAY_AUTHOR": "claude", "EXTRA": "1"}}"#,
    )
    .unwrap();

    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stderr(contains(
            "kept your changes to worktrees/app/edited/CLAUDE.local.md",
        ));
    assert_eq!(read(&edited.join("CLAUDE.local.md")), "my own notes\n");
    let settings: serde_json::Value = serde_json::from_str(&read(&settings_path)).unwrap();
    assert_eq!(
        settings["permissions"]["allow"][0], "Bash(npm test)",
        "{settings}"
    );
    assert_eq!(settings["env"]["EXTRA"], "1", "{settings}");
    let untouched = root.join("worktrees/app/untouched");
    assert_eq!(
        read(&untouched.join("CLAUDE.local.md")),
        "the new pointer\n"
    );
}

#[test]
fn a_copied_settings_file_is_merged_not_replaced() {
    let env = Env::new();
    env.write_config("[worktree]\ncopy = [\"settings.local.json\"]\n");
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    // The first worktree hides .claude/settings.local.json in the clone, so it's copied.
    env.wb(&root)
        .args(["worktree", "new", "app", "first"])
        .assert()
        .success();
    let main = root.join("repos/app");
    fs::create_dir_all(main.join(".claude")).unwrap();
    fs::write(
        main.join(".claude/settings.local.json"),
        r#"{"permissions": {"allow": ["Bash(make)"]}}"#,
    )
    .unwrap();

    env.wb(&root)
        .args(["worktree", "new", "app", "second"])
        .assert()
        .success();
    let settings: serde_json::Value = serde_json::from_str(&read(
        &root.join("worktrees/app/second/.claude/settings.local.json"),
    ))
    .unwrap();
    assert_eq!(
        settings["permissions"]["allow"][0], "Bash(make)",
        "{settings}"
    );
    assert_eq!(settings["env"]["WORKBAY_AUTHOR"], "claude", "{settings}");
}

#[test]
fn upgrade_leaves_worktrees_outside_the_workspace_alone() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let outside = env.path().join("scratch");
    env.git(
        &root.join("repos/app"),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "exp",
            outside.to_str().unwrap(),
        ],
    );
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("scratch").not());
    assert!(!outside.join("CLAUDE.local.md").exists());
    assert!(!outside.join(".claude").exists());
}

#[test]
fn worktree_files_keep_the_rest_of_the_exclude_file() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    // Not UTF-8: a Latin-1 comment.
    let original: &[u8] = b"# r\xe9sum\xe9\n/secret\n";
    let exclude = root.join("repos/app/.git/info/exclude");
    fs::write(&exclude, original).unwrap();
    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success();
    let bytes = fs::read(&exclude).unwrap();
    assert!(bytes.starts_with(original), "{bytes:?}");
    assert!(
        String::from_utf8_lossy(&bytes).contains("\n/CLAUDE.local.md\n"),
        "{bytes:?}"
    );
}

#[test]
fn upgrade_warns_about_a_clone_it_cant_read_and_carries_on() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args([
            "repo",
            "add",
            env.upstream("lib").to_str().unwrap(),
            "--name",
            "lib",
        ])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success();
    fs::remove_file(root.join("worktrees/app/topic/CLAUDE.local.md")).unwrap();
    let git_dir = root.join("repos/lib/.git");
    fs::remove_dir_all(&git_dir).unwrap();
    fs::write(&git_dir, "gitdir: /nonexistent\n").unwrap();

    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stderr(contains("repos/lib"))
        .stdout(contains("worktrees/app/topic/CLAUDE.local.md"));
}

#[test]
fn the_push_line_quotes_the_branch() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    // Git allows `$` in a branch name; pasted unquoted, the shell would expand it.
    env.wb(&root)
        .args(["worktree", "new", "app", "fix$HOME"])
        .assert()
        .success();
    let pointer = read(&root.join("worktrees/app/fix$HOME/CLAUDE.local.md"));
    assert!(
        pointer.contains("`git push -u origin 'tester/fix$HOME'`"),
        "{pointer}"
    );
}
