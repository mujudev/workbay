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
        &format!("notes/plans/{stem}.md [active"),
        "Fix login",
        "1. [ ] First step",
        "(claude): Found the bug",
        "(claude): Wrote a failing test",
        // Inside the worktree its plan claims, the plan name can be left out.
        "log it: wb plan note \"<what it did; what's next>\"",
        "tester/fix-login",
        "1 other open plan",
    ] {
        assert!(brief.contains(expected), "no {expected:?} in:\n{brief}");
    }
    assert!(!brief.contains("Other work"), "{brief}");

    // The command it suggests works from there.
    env.wb(&inside)
        .args(["plan", "note", "Logged from the worktree"])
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

#[test]
fn brief_never_suggests_a_command_built_from_an_unsafe_plan_name() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(&env, &root, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success();
    // A workspace can be someone else's repo: its plan names are untrusted.
    fs::rename(&plan, root.join("notes/plans/2026-01-01-x;touch pwned;.md")).unwrap();

    let brief = env.stdout(&root.join("worktrees/app/fix-login"), &["brief"]);
    assert!(brief.contains("Fix login"), "{brief}");
    assert!(!brief.contains("wb plan note 2026-01-01-x;"), "{brief}");
    assert!(
        brief.contains("wb plan note \"<what it did; what's next>\""),
        "{brief}"
    );
}

#[test]
fn brief_and_status_agree_on_who_owns_a_worktree() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(&env, &root, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login"])
        .assert()
        .success();
    // Written by hand: only the branch.
    let text = support::read(&plan).replace(
        "  - repo: <repo>\n    branch: <branch>\n    worktree: worktrees/<repo>/<topic>\n    pr:",
        "  - branch: tester/fix-login\n    pr:",
    );
    assert!(text.contains("  - branch: tester/fix-login\n"), "{text}");
    fs::write(&plan, text).unwrap();

    let rows = env.json(&root, &["status", "--json"])["worktrees"].clone();
    let owner = rows[1]["plan"].as_str().unwrap();
    assert!(owner.ends_with("fix-login.md (draft)"), "{rows}");
    let brief = env.stdout(&root.join("worktrees/app/fix-login"), &["brief"]);
    assert!(brief.contains("1. [ ] First step"), "{brief}");
    assert!(!brief.contains("No plan claims"), "{brief}");
}

#[test]
fn brief_reports_no_drift_when_it_cant_read_the_repos() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success();
    let git_dir = root.join("repos/app/.git");
    fs::remove_dir_all(&git_dir).unwrap();
    fs::write(&git_dir, "gitdir: /nonexistent\n").unwrap();

    let brief = env.stdout(&root, &["brief"]);
    assert!(brief.contains("couldn't read repo status"), "{brief}");
    assert!(!brief.contains("doesn't exist"), "{brief}");
}

#[test]
fn brief_says_who_keeps_the_plan_current() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/fix");
    let brief = |author: &str| {
        let output = env
            .wb(&worktree)
            .arg("brief")
            .env("WORKBAY_AUTHOR", author)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(
        brief("claude").contains("No owner yet"),
        "{}",
        brief("claude")
    );
    env.wb(&root)
        .args(["plan", "set", "fix-login", "owner=claude"])
        .assert()
        .success();
    assert!(
        brief("claude").contains("claude owns this plan, and that's your name"),
        "{}",
        brief("claude")
    );
    assert!(
        brief("codex").contains("claude owns this plan"),
        "{}",
        brief("codex")
    );
}

#[test]
fn a_shared_author_name_doesnt_claim_ownership_for_every_session() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "set", "fix-login", "owner=claude"])
        .assert()
        .success();
    let output = env
        .wb(&root.join("worktrees/app/fix"))
        .arg("brief")
        .env("WORKBAY_AUTHOR", "claude")
        .output()
        .unwrap();
    let brief = String::from_utf8(output.stdout).unwrap();
    assert!(
        brief.contains("if you're the session that claimed it"),
        "{brief}"
    );
}

#[test]
fn brief_says_how_to_start_and_flags_template_text_at_the_root() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let brief = env.stdout(&root, &["brief"]);
    assert!(brief.contains("start one with `wb plan new"), "{brief}");
    env.wb(&root)
        .args(["plan", "new", "Fix login"])
        .assert()
        .success()
        .stderr(contains("wb plan set fix-login owner="));
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    let brief = env.stdout(&root, &["brief"]);
    assert!(brief.contains("still has the template's text"), "{brief}");
    assert!(
        brief.contains("edit those sections in notes/plans/"),
        "{brief}"
    );
    assert!(!brief.contains("`wb plan step` and"), "{brief}");
}

#[test]
fn the_root_brief_shows_what_a_waiting_plan_waits_for() {
    let env = Env::new();
    let root = env.workspace("demo");
    new_plan(&env, &root, "Migrate ledger");
    new_plan(&env, &root, "Quiet work");
    env.wb(&root)
        .args(["plan", "set", "migrate-ledger", "waiting_on=you"])
        .assert()
        .success();
    for (plan, note) in [
        ("migrate-ledger", "Review the API shape, then say go"),
        ("quiet-work", "Nothing to see"),
    ] {
        env.wb(&root)
            .args(["plan", "note", plan, note, "--author", "sam"])
            .assert()
            .success();
    }
    let brief = env.stdout(&root, &["brief"]);
    // The latest entry says what's wanted, without opening the plan.
    assert!(
        brief.contains("(sam): Review the API shape, then say go"),
        "{brief}"
    );
    assert!(!brief.contains("Nothing to see"), "{brief}");
}

#[test]
fn the_root_brief_counts_an_uncommitted_plan_once() {
    let env = Env::new();
    let root = env.workspace("demo");
    let plan = new_plan(&env, &root, "Fix login");
    env.git(&root, &["add", "--", plan.to_str().unwrap()]);
    env.git(&root, &["commit", "-qm", "plan: fix login"]);
    env.wb(&root)
        .args(["plan", "set", "fix-login", "status=active"])
        .assert()
        .success();
    let brief = env.stdout(&root, &["brief"]);
    // The plan has a bullet of its own; the count is only for files nothing else names.
    assert!(!brief.contains("uncommitted file"), "{brief}");
    fs::write(root.join("scratch.txt"), "x\n").unwrap();
    let brief = env.stdout(&root, &["brief"]);
    assert!(brief.contains("1 other uncommitted file"), "{brief}");
}

#[test]
fn the_root_brief_counts_other_files_whatever_gits_untracked_setting() {
    let env = Env::new();
    let root = env.workspace("demo");
    // With untracked files hidden from `git status`, a new plan and another agent's edit
    // must still not cancel out.
    env.git(&root, &["config", "status.showUntrackedFiles", "no"]);
    new_plan(&env, &root, "Fix login");
    fs::write(root.join("README.md"), "edited by another agent\n").unwrap();
    let brief = env.stdout(&root, &["brief"]);
    assert!(brief.contains("1 other uncommitted file"), "{brief}");
}
