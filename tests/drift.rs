//! Drift: where plans and git disagree, in `wb status --by-plan`, `wb plan check`,
//! `wb brief`, and `wb doctor`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

fn new_plan(env: &Env, root: &Path, title: &str) -> PathBuf {
    PathBuf::from(env.stdout(root, &["plan", "new", title]).trim())
}

fn set(path: &Path, from: &str, to: &str) {
    let text = read(path);
    assert!(text.contains(from), "no {from:?} in {}", path.display());
    fs::write(path, text.replacen(from, to, 1)).unwrap();
}

fn commit(env: &Env, dir: &Path, name: &str, date: Option<&str>) {
    fs::write(dir.join(name), "content\n").unwrap();
    env.git(dir, &["add", name]);
    match date {
        Some(date) => env.git(dir, &["commit", "-qm", name, "--date", date]),
        None => env.git(dir, &["commit", "-qm", name]),
    };
}

/// Commits the workspace's plans, so only later edits count as unsaved.
fn save_plans(env: &Env, root: &Path) {
    env.git(root, &["add", "notes/plans"]);
    env.git(root, &["commit", "-qm", "plan: plans"]);
}

/// Dates the plan's log entries in 2020, as if it was last logged long ago.
fn age_log(path: &Path) {
    let text: String = read(path)
        .lines()
        .map(|line| match line.strip_prefix("- 20") {
            Some(rest) if rest.len() > 8 => format!("- 2020-01-01{}\n", &rest[8..]),
            _ => format!("{line}\n"),
        })
        .collect();
    fs::write(path, text).unwrap();
}

/// A workspace with one plan, its worktree, and a commit there newer than the plan's
/// last log entry.
fn workspace_with_unlogged_commit(env: &Env) -> (PathBuf, PathBuf) {
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(env, &root, "Unlogged");
    env.wb(&root)
        .args(["worktree", "new", "app", "unlogged", "--plan", "unlogged"])
        .assert()
        .success();
    age_log(&plan);
    save_plans(env, &root);
    commit(env, &root.join("worktrees/app/unlogged"), "a.txt", None);
    (root, plan)
}

#[test]
fn status_by_plan_lists_each_plans_drift() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plans: Vec<PathBuf> = ["Unlogged", "Shipped", "Finished", "Gone", "Unsaved", "Fine"]
        .iter()
        .map(|title| new_plan(&env, &root, title))
        .collect();
    for (name, plan) in [
        ("unlogged", "unlogged"),
        ("shipped", "shipped"),
        ("finished", "finished"),
    ] {
        env.wb(&root)
            .args(["worktree", "new", "app", name, "--plan", plan])
            .assert()
            .success();
    }
    env.wb(&root)
        .args(["worktree", "new", "app", "stray"])
        .assert()
        .success();
    set(&plans[2], "status: active", "status: done");
    set(
        &plans[3],
        "worktree: worktrees/<repo>/<topic>",
        "worktree: worktrees/app/gone",
    );
    save_plans(&env, &root);
    set(&plans[4], "status: draft", "status: active");

    let worktrees = root.join("worktrees/app");
    commit(
        &env,
        &worktrees.join("unlogged"),
        "a.txt",
        Some("2099-01-01T00:00:00"),
    );
    commit(&env, &worktrees.join("finished"), "b.txt", None);
    commit(&env, &worktrees.join("shipped"), "c.txt", None);
    let shipped = env.git(&worktrees.join("shipped"), &["rev-parse", "HEAD"]);
    let gh = env.fake_gh(&[("tester/shipped", &format!("#5 MERGED {}", shipped.trim()))]);

    let output = env
        .wb(&root)
        .args(["status", "--by-plan", "--json"])
        .env("WORKBAY_GH", &gh)
        .output()
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let drift = |title: &str| -> Vec<String> {
        let plan = json["plans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|plan| plan["title"] == title)
            .unwrap_or_else(|| panic!("no plan {title}: {json}"));
        plan["drift"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["kind"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(drift("Unlogged"), ["unlogged_commits"], "{json}");
    // Its commit was never logged either: it's newer than the worktree's start.
    assert_eq!(
        drift("Shipped"),
        ["merged_but_open", "unlogged_commits"],
        "{json}"
    );
    assert_eq!(drift("Finished"), ["unpushed_work"], "{json}");
    assert_eq!(drift("Gone"), ["missing_worktree"], "{json}");
    assert_eq!(drift("Unsaved"), ["unsaved_edits"], "{json}");
    assert!(drift("Fine").is_empty(), "{json}");
    assert_eq!(
        json["unclaimed"][0]["path"], "worktrees/app/stray",
        "{json}"
    );

    let text = env.stdout(&root, &["status", "--by-plan", "--offline"]);
    assert!(
        text.contains("1 commit newer than the last progress log entry"),
        "{text}"
    );
}

#[test]
fn plan_check_exits_nonzero_on_drift() {
    let env = Env::new();
    let (root, _) = workspace_with_unlogged_commit(&env);
    let fine = new_plan(&env, &root, "Fine");
    save_plans(&env, &root);

    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .code(1)
        .stdout(contains(
            "worktrees/app/unlogged: 1 commit newer than the last progress log entry",
        ));
    let stem = fine.file_stem().unwrap().to_str().unwrap();
    env.wb(&root)
        .args(["plan", "check", stem])
        .assert()
        .success()
        .stdout("")
        .stderr(contains("no drift"));

    // Logging the commit, and saving the plan, clears it.
    env.wb(&root)
        .args(["plan", "note", "unlogged", "Did a"])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .code(1)
        .stdout(
            contains("changes not committed to the workspace")
                .and(contains("-m 'plan: unlogged: progress'")),
        );
    save_plans(&env, &root);
    env.wb(&root).args(["plan", "check"]).assert().success();
}

#[test]
fn brief_and_doctor_report_drift() {
    let env = Env::new();
    let (root, _) = workspace_with_unlogged_commit(&env);
    env.wb(&root)
        .args(["worktree", "new", "app", "stray"])
        .assert()
        .success();
    let unlogged = "worktrees/app/unlogged: 1 commit newer than the last progress log entry";
    let stray = "worktrees/app/stray: no plan claims it";

    env.wb(&root).arg("brief").assert().success().stdout(
        contains("Needs attention")
            .and(contains(unlogged))
            .and(contains(stray)),
    );
    // Inside the worktree, only its own plan's drift.
    env.wb(&root.join("worktrees/app/unlogged"))
        .arg("brief")
        .assert()
        .success()
        .stdout(contains(unlogged).and(contains(stray).not()));
    env.wb(&root)
        .arg("doctor")
        .assert()
        .success()
        .stdout(contains(unlogged).and(contains(stray)));
}

#[test]
fn doctor_reports_bad_log_entries_and_missing_worktree_files() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(&env, &root, "Sloppy");
    set(
        &plan,
        ": Plan created.\n",
        ": Plan created.\n- yesterday: did things\n",
    );
    env.wb(&root)
        .args(["worktree", "new", "app", "topic"])
        .assert()
        .success();
    fs::remove_file(root.join("worktrees/app/topic/CLAUDE.local.md")).unwrap();

    env.wb(&root).arg("doctor").assert().success().stdout(
        contains("isn't a log entry (`- YYYY-MM-DD (author): text`): - yesterday: did things").and(
            contains("worktrees/app/topic is missing CLAUDE.local.md; `wb upgrade` adds it"),
        ),
    );
}

#[test]
fn a_worktree_another_plan_claims_isnt_missing() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "First");
    let second = new_plan(&env, &root, "Second");
    env.wb(&root)
        .args(["worktree", "new", "app", "shared", "--plan", "first"])
        .assert()
        .success();
    set(
        &second,
        "worktree: worktrees/<repo>/<topic>",
        "worktree: worktrees/app/shared",
    );
    save_plans(&env, &root);
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .stdout(contains("doesn't exist").not());
}

#[test]
fn commits_on_the_day_a_plan_starts_count_as_unlogged() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    // "Plan created." is dated today, and so is the commit: the date alone can't tell
    // which came first.
    new_plan(&env, &root, "Today");
    env.wb(&root)
        .args(["worktree", "new", "app", "today", "--plan", "today"])
        .assert()
        .success();
    save_plans(&env, &root);
    env.wb(&root).args(["plan", "check"]).assert().success();
    commit(&env, &root.join("worktrees/app/today"), "a.txt", None);
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .failure()
        .stdout(contains("1 commit"));
}

#[test]
fn claiming_another_worktree_keeps_the_first_ones_unlogged_commits() {
    let env = Env::new();
    let (root, _) = workspace_with_unlogged_commit(&env);
    env.wb(&root)
        .args(["worktree", "new", "app", "second", "--plan", "unlogged"])
        .assert()
        .success();
    save_plans(&env, &root);
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .failure()
        .stdout(contains("worktrees/app/unlogged: 1 commit"));
}

#[test]
fn a_log_entry_written_by_hand_the_same_day_counts() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(&env, &root, "Today");
    env.wb(&root)
        .args(["worktree", "new", "app", "today", "--plan", "today"])
        .assert()
        .success();
    commit(&env, &root.join("worktrees/app/today"), "a.txt", None);
    let date = read(&plan)
        .lines()
        .find_map(|line| line.strip_prefix("created: ").map(str::to_owned))
        .unwrap();
    set(
        &plan,
        "Plan created.\n",
        &format!("Plan created.\n- {date}: Added a.txt; next: tests.\n"),
    );
    save_plans(&env, &root);
    env.wb(&root).args(["plan", "check"]).assert().success();
}

#[test]
fn edits_in_a_main_clone_are_drift() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    // Untracked files like .env belong in the main clone.
    fs::write(root.join("repos/app/.env"), "TOKEN=1\n").unwrap();
    env.wb(&root).args(["plan", "check"]).assert().success();
    fs::write(
        root.join("repos/app/README.md"),
        "edited in the main clone\n",
    )
    .unwrap();
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .failure()
        .stdout(contains("repos/app: 1 change to tracked files").and(contains("worktree")));
    env.wb(&root)
        .arg("brief")
        .assert()
        .success()
        .stdout(contains("repos/app: 1 change to tracked files"));
    env.wb(&root)
        .arg("doctor")
        .assert()
        .stdout(contains("repos/app: 1 change to tracked files"));
}

#[test]
fn unpushed_commits_show_without_an_upstream() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "local"])
        .assert()
        .success();
    commit(&env, &root.join("worktrees/app/local"), "a.txt", None);
    env.wb(&root)
        .args(["status", "--offline"])
        .assert()
        .success()
        .stdout(contains("no upstream, 1 unpushed"));
    let rows = env.json(&root, &["status", "--offline", "--json"]);
    assert_eq!(rows["worktrees"][1]["unpushed"], 1, "{rows}");
}

#[test]
fn checks_say_they_work_from_the_last_fetch() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .success()
        .stderr(contains("last fetch"));
    env.wb(&root)
        .args(["clean", "--dry-run", "--offline"])
        .assert()
        .success()
        .stderr(contains("last fetch"));
}

#[test]
fn a_branch_whose_upstream_is_gone_isnt_unpushed() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "merged"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/merged");
    commit(&env, &worktree, "a.txt", None);
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    // The pull request was squash-merged and GitHub deleted the branch.
    env.git(
        &worktree,
        &["push", "-q", "origin", "--delete", "tester/merged"],
    );
    env.git(&worktree, &["fetch", "-q", "--prune"]);
    env.wb(&root)
        .args(["status", "--offline"])
        .assert()
        .success()
        .stdout(contains("upstream gone").and(contains("unpushed").not()));
}

#[test]
fn worktree_new_activates_a_draft_that_already_lists_it() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(&env, &root, "Fix login");
    // The entry is already there, written by hand: nothing to add.
    set(&plan, "repo: <repo>", "repo: app");
    set(&plan, "branch: <branch>", "branch: tester/fix");
    set(
        &plan,
        "worktree: worktrees/<repo>/<topic>",
        "worktree: worktrees/app/fix",
    );
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    assert!(read(&plan).contains("status: active"), "{}", read(&plan));
}

#[test]
fn status_by_plan_lists_main_clone_edits_and_grammar_fits_the_count() {
    let env = Env::new();
    let (root, _) = workspace_with_unlogged_commit(&env);
    fs::write(
        root.join("repos/app/README.md"),
        "edited in the main clone\n",
    )
    .unwrap();
    env.wb(&root)
        .args(["status", "--by-plan", "--offline"])
        .assert()
        .success()
        .stdout(
            contains("repos/app: 1 change to tracked files")
                .and(contains("1 commit newer"))
                .and(contains("log it with")),
        );
}

#[test]
fn a_merged_branch_on_an_open_plan_is_drift_offline() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Ship it");
    env.wb(&root)
        .args(["worktree", "new", "app", "ship", "--plan", "ship-it"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/ship");
    commit(&env, &worktree, "a.txt", None);
    env.wb(&root)
        .args(["plan", "note", "ship-it", "Done"])
        .assert()
        .success();
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    env.git(&worktree, &["push", "-q", "origin", "HEAD:main"]);
    env.git(&root.join("repos/app"), &["fetch", "-q"]);
    save_plans(&env, &root);
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .failure()
        .stdout(contains("merged into main").and(contains("wb plan done")));
}

#[test]
fn a_merged_worktree_cleaned_away_still_leaves_its_plan_flagged() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Ship it");
    env.wb(&root)
        .args(["worktree", "new", "app", "ship", "--plan", "ship-it"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/ship");
    commit(&env, &worktree, "a.txt", None);
    env.wb(&root)
        .args(["plan", "note", "ship-it", "Done"])
        .assert()
        .success();
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    env.git(&worktree, &["push", "-q", "origin", "HEAD:main"]);
    env.git(&root.join("repos/app"), &["fetch", "-q"]);
    save_plans(&env, &root);
    env.wb(&root)
        .args(["clean", "--offline"])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .failure()
        .stdout(contains("merged into main").and(contains("wb plan done")));
}

#[test]
fn a_worktree_deleted_by_hand_can_be_recreated() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Keep going");
    env.wb(&root)
        .args(["worktree", "new", "app", "keep", "--plan", "keep-going"])
        .assert()
        .success();
    save_plans(&env, &root);
    fs::remove_dir_all(root.join("worktrees/app/keep")).unwrap();
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .failure()
        .stdout(contains("wb worktree new --plan").and(contains("fix its `repos:` block").not()));
}
