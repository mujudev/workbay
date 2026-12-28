//! `wb plan check --hook`: reminders for agent hooks (Claude Code's `Stop` and
//! `PreCompact`), driven by the hook's JSON on stdin.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

/// A workspace with plan "Unlogged", its worktree, and a commit there newer than the
/// plan's last log entry (dated 2020). Returns the root and the worktree.
fn workspace_with_unlogged_commit(env: &Env) -> (PathBuf, PathBuf) {
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = PathBuf::from(env.stdout(&root, &["plan", "new", "Unlogged"]).trim());
    env.wb(&root)
        .args(["worktree", "new", "app", "unlogged", "--plan", "unlogged"])
        .assert()
        .success();
    let text: String = read(&plan)
        .lines()
        .map(|line| match line.strip_prefix("- 20") {
            Some(rest) if rest.len() > 8 => format!("- 2020-01-01{}\n", &rest[8..]),
            _ => format!("{line}\n"),
        })
        .collect();
    fs::write(&plan, text).unwrap();
    let worktree = root.join("worktrees/app/unlogged");
    commit(env, &worktree, "a.txt");
    (root, worktree)
}

/// Commits the workspace's plans, so only the reminders a test is about fire.
fn save_plans(env: &Env, root: &Path) {
    env.git(root, &["add", "notes/plans"]);
    env.git(root, &["commit", "-qm", "plan: plans"]);
}

fn commit(env: &Env, dir: &Path, name: &str) {
    fs::write(dir.join(name), "content\n").unwrap();
    env.git(dir, &["add", name]);
    env.git(dir, &["commit", "-qm", name]);
}

fn hook_input(event: &str, cwd: &Path, stop_hook_active: bool) -> String {
    serde_json::json!({
        "hook_event_name": event,
        "cwd": cwd.display().to_string(),
        "stop_hook_active": stop_hook_active,
        "session_id": "s1",
    })
    .to_string()
}

const UNLOGGED: &str = "worktrees/app/unlogged: 1 commit(s) newer than the last progress log entry";

#[test]
fn the_stop_hook_reminds_once_per_new_unlogged_commit() {
    let env = Env::new();
    let (root, worktree) = workspace_with_unlogged_commit(&env);
    let stop = |active: bool| {
        let mut cmd = env.wb(&root);
        cmd.args(["plan", "check", "--hook"])
            .write_stdin(hook_input("Stop", &worktree, active));
        cmd
    };

    // Exit 2 keeps Claude working, with stderr as the reason.
    stop(false)
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains(UNLOGGED).and(contains("wb plan note")));
    // Already reminded about this commit: the agent can finish.
    stop(false).assert().success().stderr("");

    commit(&env, &worktree, "b.txt");
    // Claude is already continuing because of a stop hook: never block twice in a row.
    stop(true).assert().success().stderr("");
    stop(false).assert().code(2).stderr(contains(
        "2 commit(s) newer than the last progress log entry",
    ));
}

#[test]
fn the_stop_hook_is_quiet_without_unlogged_commits_and_outside_workspaces() {
    let env = Env::new();
    let (root, worktree) = workspace_with_unlogged_commit(&env);
    env.wb(&root)
        .args(["plan", "note", "unlogged", "Did a"])
        .assert()
        .success();
    save_plans(&env, &root);
    env.wb(&root)
        .args(["plan", "check", "--hook"])
        .write_stdin(hook_input("Stop", &worktree, false))
        .assert()
        .success()
        .stdout("")
        .stderr("");

    // A hook must never break the agent: outside a workspace, or with input it doesn't
    // understand, it says nothing and exits 0.
    let outside = env.path().join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    env.wb(&outside)
        .args(["plan", "check", "--hook"])
        .write_stdin(hook_input("Stop", &outside, false))
        .assert()
        .success()
        .stdout("")
        .stderr("");
    env.wb(&root)
        .args(["plan", "check", "--hook"])
        .write_stdin("not json")
        .assert()
        .success();
}

#[test]
fn the_stop_hook_follows_the_sessions_directory() {
    let env = Env::new();
    let (root, _) = workspace_with_unlogged_commit(&env);
    // Another plan's worktree, with nothing to log.
    env.wb(&root)
        .args(["plan", "new", "Other"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "app", "other", "--plan", "other"])
        .assert()
        .success();
    let other = root.join("worktrees/app/other");
    save_plans(&env, &root);

    env.wb(&root)
        .args(["plan", "check", "--hook"])
        .write_stdin(hook_input("Stop", &other, false))
        .assert()
        .success()
        .stderr("");
    // At the workspace root, every plan counts.
    env.wb(&root)
        .args(["plan", "check", "--hook"])
        .write_stdin(hook_input("Stop", &root, false))
        .assert()
        .code(2)
        .stderr(contains(UNLOGGED));
}

#[test]
fn the_pre_compact_hook_asks_the_summary_to_keep_the_plan_and_unlogged_work() {
    let env = Env::new();
    let (root, worktree) = workspace_with_unlogged_commit(&env);
    for _ in 0..2 {
        // Never blocks compaction, and doesn't wear out: stdout guides the summary.
        env.wb(&root)
            .args(["plan", "check", "--hook"])
            .write_stdin(hook_input("PreCompact", &worktree, false))
            .assert()
            .success()
            .stderr("")
            .stdout(
                contains("notes/plans/")
                    .and(contains(UNLOGGED))
                    .and(contains("wb plan note")),
            );
    }
}

#[test]
fn hook_conflicts_with_a_plan_argument() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["plan", "check", "some-plan", "--hook"])
        .assert()
        .failure()
        .stderr(contains("cannot be used with"));
}

#[test]
fn commits_after_todays_log_entry_count_as_unlogged() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["plan", "new", "Today"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "app", "today", "--plan", "today"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/today");
    commit(&env, &worktree, "first.txt");
    env.wb(&root)
        .args(["plan", "note", "today", "Did the first part"])
        .assert()
        .success();
    save_plans(&env, &root);
    let stop = || {
        let mut cmd = env.wb(&root);
        cmd.args(["plan", "check", "--hook"])
            .write_stdin(hook_input("Stop", &worktree, false));
        cmd
    };
    stop().assert().success().stderr("");

    // A commit after the note, on the same day, isn't logged yet.
    commit(&env, &worktree, "second.txt");
    stop().assert().code(2).stderr(contains(
        "worktrees/app/today: 1 commit(s) newer than the last progress log entry",
    ));
    env.wb(&root)
        .args(["plan", "check", "today"])
        .assert()
        .code(1)
        .stdout(contains("worktrees/app/today: 1 commit(s)"));
    env.wb(&root)
        .args(["plan", "note", "today", "Did the second part"])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "check", "today"])
        .assert()
        .stdout(contains("commit(s) newer").not());
}

#[test]
fn the_stop_hook_remembers_reminders_for_worktrees_outside_worktrees() {
    let env = Env::new();
    let (root, _) = workspace_with_unlogged_commit(&env);
    // A worktree made by hand outside worktrees/, claimed by its branch.
    let outside = env.path().join("elsewhere");
    env.git(
        &root.join("repos/app"),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "tester/elsewhere",
            outside.to_str().unwrap(),
        ],
    );
    let plan = fs::read_dir(root.join("notes/plans"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().ends_with("-unlogged.md"))
        .unwrap();
    let text = read(&plan).replace(
        "    pr:",
        "    pr:\n  - repo: app\n    branch: tester/elsewhere",
    );
    fs::write(&plan, text).unwrap();
    commit(&env, &outside, "x.txt");

    // A session at the workspace root sees every plan's worktrees, this one included.
    let stop = || {
        let mut cmd = env.wb(&root);
        cmd.args(["plan", "check", "--hook"])
            .write_stdin(hook_input("Stop", &root, false));
        cmd
    };
    stop()
        .assert()
        .code(2)
        .stderr(contains("elsewhere: 1 commit(s) newer"));
    stop().assert().success().stderr("");
}

#[test]
fn a_worktree_session_is_reminded_once_to_commit_its_plan_edits() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.stdout(&root, &["plan", "new", "Fix login"]);
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    env.git(&root, &["add", "-A"]);
    env.git(&root, &["commit", "-qm", "plan: fix login"]);
    let worktree = root.join("worktrees/app/fix");
    // A note from the worktree leaves the plan edited in the workspace repo.
    env.wb(&worktree)
        .args(["plan", "note", "Found it; next: a test"])
        .assert()
        .success();
    let stop = || {
        env.wb(&root)
            .args(["plan", "check", "--hook"])
            .write_stdin(hook_input("Stop", &worktree, false))
            .assert()
    };
    stop().code(2).stderr(
        contains("commit the plan edits")
            .and(contains("git -C \"$(wb root)\" add -- notes/plans/")),
    );
    // Once per state of the plan file.
    stop().success();
    env.wb(&worktree)
        .args(["plan", "note", "Wrote the test"])
        .assert()
        .success();
    stop().code(2);
}

#[test]
fn the_plan_edit_reminder_is_only_for_this_sessions_own_edits() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = PathBuf::from(env.stdout(&root, &["plan", "new", "Fix login"]).trim());
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    save_plans(&env, &root);
    let worktree = root.join("worktrees/app/fix");
    let stop = || {
        env.wb(&root)
            .args(["plan", "check", "--hook"])
            .write_stdin(hook_input("Stop", &worktree, false))
            .assert()
    };
    // Another session edits the plan (by hand, from the root): not this session's to commit.
    fs::write(
        &plan,
        read(&plan).replace("First step", "First step, edited elsewhere"),
    )
    .unwrap();
    stop().success();
    // After this session's own note, it is; and a second plan's edits don't make it repeat.
    env.wb(&worktree)
        .args(["plan", "note", "Found it"])
        .assert()
        .success();
    stop().code(2);
    stop().success();
}
