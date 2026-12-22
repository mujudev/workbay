//! `wb brief`: the session-start snapshot, for the whole workspace at its root and for
//! one plan inside a worktree.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::Env;

fn new_plan(env: &Env, root: &Path, title: &str) -> PathBuf {
    PathBuf::from(env.stdout(root, &["plan", "new", title]).trim())
}

#[test]
fn brief_in_a_worktree_focuses_on_the_plan_that_owns_it() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(&env, &root, "Fix login");
    new_plan(&env, &root, "Other work");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success();
    for note in ["Found the bug", "Wrote a failing test"] {
        env.wb(&root)
            .args(["plan", "note", "fix-login", note, "--author", "claude"])
            .assert()
            .success();
    }
    // Anywhere inside the worktree, as when an agent starts in a subdirectory.
    let inside = root.join("worktrees/app/fix-login/deep/er");
    fs::create_dir_all(&inside).unwrap();

    let brief = env.stdout(&inside, &["brief"]);
    let stem = plan.file_stem().unwrap().to_str().unwrap();
    for expected in [
        "## Worktree snapshot: worktrees/app/fix-login (from `wb brief` at session start)",
        &format!("Workspace demo at {}", root.display()),
        &format!("notes/plans/{stem}.md [draft"),
        "Fix login",
        "- [ ] First step",
        "(claude): Found the bug",
        "(claude): Wrote a failing test",
        &format!("wb plan note {stem} \"<what it did; what's next>\""),
        "tester/fix-login",
        "1 other open plan",
    ] {
        assert!(brief.contains(expected), "no {expected:?} in:\n{brief}");
    }
    assert!(!brief.contains("Other work"), "{brief}");

    // The command it suggests works from there.
    env.wb(&inside)
        .args(["plan", "note", stem, "Logged from the worktree"])
        .assert()
        .success();
}

#[test]
fn brief_in_an_unclaimed_worktree_says_to_find_its_plan() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "loose"])
        .assert()
        .success();
    env.wb(&root.join("worktrees/app/loose"))
        .arg("brief")
        .assert()
        .success()
        .stdout(
            contains("## Worktree snapshot: worktrees/app/loose")
                .and(contains("No plan claims this worktree")),
        );
}

#[test]
fn brief_outside_worktrees_covers_the_whole_workspace() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Fix login");
    for dir in [root.clone(), root.join("repos/app"), root.join("notes")] {
        env.wb(&dir).arg("brief").assert().success().stdout(
            contains("## Workspace snapshot: demo")
                .and(contains("Fix login"))
                .and(contains("Worktree snapshot").not()),
        );
    }
}
