//! The plan log, plan lifecycle, plans claiming worktrees, and `wb clean`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

/// A workspace with `app` cloned and a plan titled `title`. Returns the root and the
/// plan's path.
fn workspace_with_plan(env: &Env, title: &str) -> (PathBuf, PathBuf) {
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = new_plan(env, &root, title);
    (root, plan)
}

fn new_plan(env: &Env, root: &Path, title: &str) -> PathBuf {
    PathBuf::from(env.stdout(root, &["plan", "new", title]).trim())
}

/// Commits a new file in `dir`, with an author date of `date` if given.
fn commit(env: &Env, dir: &Path, name: &str, date: Option<&str>) {
    fs::write(dir.join(name), "content\n").unwrap();
    env.git(dir, &["add", name]);
    match date {
        Some(date) => env.git(dir, &["commit", "-qm", name, "--date", date]),
        None => env.git(dir, &["commit", "-qm", name]),
    };
}

#[test]
fn notes_go_to_the_progress_log_with_an_author() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");

    env.wb(&root)
        .args([
            "plan",
            "note",
            "fix-login",
            "Found the bug",
            "--author",
            "claude",
        ])
        .assert()
        .success()
        .stderr(contains("logged in notes/plans/"));
    env.wb(&root)
        .args(["plan", "note", "fix-login", "Fixed it\nnext: tests"])
        .env("WORKBAY_AUTHOR", "codex")
        .assert()
        .success();
    // Without --author or WORKBAY_AUTHOR, git's user.name.
    env.wb(&root)
        .args(["plan", "note", "fix-login", "Reviewed"])
        .assert()
        .success();

    let text = read(&plan);
    let log = text.split("## Progress log").nth(1).unwrap();
    for entry in [
        ": Plan created.\n- ",
        " (claude): Found the bug\n",
        " (codex): Fixed it\n  next: tests\n",
        " (Test): Reviewed\n\n## Open questions",
    ] {
        assert!(log.contains(entry), "no {entry:?} in:\n{log}");
    }

    let shown = env.json(&root, &["plan", "show", "fix-login", "--json"]);
    let entries = shown["log"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[1]["author"], "claude");
    assert_eq!(entries[2]["text"], "Fixed it\nnext: tests");
    assert_eq!(shown["open_steps"], serde_json::json!(["First step"]));
    assert_eq!(shown["updated"], entries[3]["date"]);
    assert_eq!(shown["owner"], serde_json::Value::Null);

    env.wb(&root)
        .args(["plan", "show", "fix-login", "--log", "2"])
        .assert()
        .success()
        .stdout(
            contains("# Fix login")
                .and(contains("1. [ ] First step"))
                .and(contains("latest 2 of 4"))
                .and(contains("(Test): Reviewed"))
                .and(contains("Found the bug").not()),
        );
}

#[test]
fn notes_refuse_empty_text_and_unknown_plans() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let before = read(&plan);
    env.wb(&root)
        .args(["plan", "note", "fix-login", "  "])
        .assert()
        .failure()
        .stderr(contains("the log entry is empty"));
    env.wb(&root)
        .args(["plan", "note", "nope", "text"])
        .assert()
        .failure()
        .stderr(contains("no plan matches 'nope'"));
    assert_eq!(read(&plan), before);
}

#[test]
fn plan_done_logs_runs_hooks_and_reminds_about_the_outcome() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let hook_log = env.path().join("hook.log");
    env.write_config(&format!(
        "[hooks]\npost_plan_done = [\"echo \\\"$WORKBAY_PLAN $WORKBAY_PLAN_STATUS\\\" > {}\"]\n",
        hook_log.display()
    ));

    env.wb(&root)
        .args(["plan", "done", "fix-login", "--note", "Shipped in #4"])
        .assert()
        .success()
        .stderr(contains("marked notes/plans/").and(contains("fill in its Outcome section")));
    let text = read(&plan);
    assert!(text.contains("status: done "), "{text}");
    assert!(text.contains("(Test): Shipped in #4\n"), "{text}");
    assert!(read(&hook_log).trim().ends_with("fix-login.md done"));
    env.wb(&root)
        .args(["plan", "done", "fix-login"])
        .assert()
        .success()
        .stderr(contains("is already done"));
    env.wb(&root)
        .args(["plan", "ls"])
        .assert()
        .success()
        .stderr(contains("no open plans"));

    // With an Outcome written, no reminder; --abandoned sets that status.
    let spike = new_plan(&env, &root, "Spike");
    let filled = read(&spike).replace(
        "Filled in when the plan is done or abandoned: what shipped, what changed from the plan, and follow-ups.",
        "Didn't pan out.",
    );
    fs::write(&spike, filled).unwrap();
    env.wb(&root)
        .args(["plan", "done", "spike", "--abandoned"])
        .assert()
        .success()
        .stderr(contains("abandoned").and(contains("Outcome").not()));
    assert!(read(&spike).contains("status: abandoned"));
    assert!(read(&spike).contains("(Test): Plan abandoned.\n"));
}

#[test]
fn worktree_new_records_the_worktree_in_its_plan() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");

    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success()
        .stderr(contains("recorded it in notes/plans/").and(contains("wb plan note")));
    let text = read(&plan);
    assert!(
        text.contains(
            "  - repo: app\n    branch: tester/fix-login\n    worktree: worktrees/app/fix-login\n"
        ),
        "{text}"
    );
    let rows = env.json(&root, &["status", "--json", "--offline"])["worktrees"].clone();
    assert!(
        rows[1]["plan"]
            .as_str()
            .unwrap()
            .ends_with("fix-login.md (active)"),
        "{rows}"
    );

    // A second worktree is appended; a missing plan fails before anything is created.
    env.wb(&root)
        .args(["wt", "new", "app", "fix-login-2", "--plan", "fix-login"])
        .assert()
        .success();
    let repos = env.json(&root, &["plan", "show", "fix-login", "--json"])["repos"].clone();
    assert_eq!(repos.as_array().unwrap().len(), 2, "{repos}");
    env.wb(&root)
        .args(["worktree", "new", "app", "other", "--plan", "nope"])
        .assert()
        .failure()
        .stderr(contains("no plan matches 'nope'"));
    assert!(!root.join("worktrees/app/other").exists());
}

#[test]
fn clean_removes_finished_worktrees_and_keeps_work() {
    let env = Env::new();
    let (root, _) = workspace_with_plan(&env, "Fix login");
    new_plan(&env, &root, "Spike");
    let hook_log = env.path().join("hook.log");
    env.write_config(&format!(
        "[hooks]\npost_clean = [\"printf '%s' \\\"$WORKBAY_REMOVED\\\" > {}\"]\n",
        hook_log.display()
    ));
    let new = |branch: &str, plan: Option<&str>| {
        let mut args = vec!["worktree", "new", "app", branch];
        if let Some(plan) = plan {
            args.extend(["--plan", plan]);
        }
        env.wb(&root).args(&args).assert().success();
        root.join("worktrees/app").join(branch)
    };

    // Plan done, work pushed, with a commit dated after the plan's last log entry.
    let done = new("fix-login", Some("fix-login"));
    commit(&env, &done, "a.txt", Some("2099-01-01T00:00:00"));
    env.git(&done, &["push", "-q", "-u", "origin", "HEAD"]);
    // Merged into main upstream, no plan.
    let merged = new("merged", None);
    commit(&env, &merged, "b.txt", None);
    env.git(&merged, &["push", "-q", "-u", "origin", "HEAD"]);
    env.git(&merged, &["push", "-q", "origin", "HEAD:main"]);
    // Plan abandoned, but a commit on no remote.
    let unpushed = new("spike", Some("spike"));
    commit(&env, &unpushed, "c.txt", None);
    // Pushed but never committed to: not finished.
    let fresh = new("fresh", None);
    env.git(&fresh, &["push", "-q", "-u", "origin", "HEAD"]);

    // `plan done` is when unlogged work still has a chance to be logged.
    env.wb(&root)
        .args(["plan", "done", "fix-login"])
        .assert()
        .success()
        .stderr(contains(
            "worktrees/app/fix-login: 1 commit newer than the last progress log entry",
        ));
    env.wb(&root)
        .args(["plan", "done", "spike", "--abandoned"])
        .assert()
        .success();
    env.git(&root.join("repos/app"), &["fetch", "-q"]);

    env.wb(&root)
        .args(["clean", "--dry-run"])
        .assert()
        .success()
        .stdout(contains("worktrees/app/fix-login\n").and(contains("worktrees/app/fresh").not()))
        // `plan done` already warned, and its entry covers the commits it saw.
        .stderr(
            contains("would remove worktrees/app/merged (its branch is merged into main)")
                .and(contains("newer than the last progress log entry").not()),
        );
    assert!(done.exists() && merged.exists());

    env.wb(&root)
        .arg("clean")
        .assert()
        .success()
        .stdout(contains("worktrees/app/fix-login\nworktrees/app/merged\n"))
        .stderr(
            contains("kept worktrees/app/spike")
                .and(contains("not on any remote"))
                .and(contains("removed 2 worktrees")),
        );
    assert!(!done.exists() && !merged.exists());
    assert!(unpushed.exists() && fresh.exists());
    assert_eq!(
        read(&hook_log),
        "worktrees/app/fix-login\nworktrees/app/merged"
    );
}

#[test]
fn clean_trusts_a_merged_pull_request_only_for_the_worktrees_commits() {
    let env = Env::new();
    let (root, _) = workspace_with_plan(&env, "Unused");
    let names = ["squashed", "behind", "moved", "reused"];
    for name in names {
        env.wb(&root)
            .args(["worktree", "new", "app", name])
            .assert()
            .success();
    }
    let dir = |name: &str| root.join("worktrees/app").join(name);
    let head = |name: &str| {
        env.git(&dir(name), &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    // Every branch has commits on no remote, as after a squash merge that deleted the
    // remote branch.
    // - squashed: HEAD is the merged pull request's head.
    commit(&env, &dir("squashed"), "a.txt", None);
    let squashed_pr = head("squashed");
    // - behind: the pull request had one more commit than this worktree.
    commit(&env, &dir("behind"), "b.txt", None);
    commit(&env, &dir("behind"), "b2.txt", None);
    let behind_pr = head("behind");
    env.git(&dir("behind"), &["reset", "-q", "--hard", "HEAD~1"]);
    // - moved: a commit after the pull request merged.
    commit(&env, &dir("moved"), "c.txt", None);
    let moved_pr = head("moved");
    commit(&env, &dir("moved"), "c2.txt", None);
    // - reused: the branch name had an old merged pull request; this is new work, pushed.
    commit(&env, &dir("reused"), "d.txt", None);
    env.git(&dir("reused"), &["push", "-q", "-u", "origin", "HEAD"]);
    let reused_pr = "1".repeat(40);

    let gh = env.fake_gh(&[
        ("tester/squashed", &format!("#8 MERGED {squashed_pr}")),
        ("tester/behind", &format!("#9 MERGED {behind_pr}")),
        ("tester/moved", &format!("#10 MERGED {moved_pr}")),
        ("tester/reused", &format!("#11 MERGED {reused_pr}")),
    ]);

    env.wb(&root)
        .arg("clean")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stderr(
            contains("worktrees/app/squashed (pull request #8 is merged)")
                .and(contains("worktrees/app/behind (pull request #9 is merged)"))
                .and(contains("worktrees/app/moved").not())
                .and(contains("worktrees/app/reused").not()),
        );
    assert!(!dir("squashed").exists() && !dir("behind").exists());
    assert!(dir("moved").exists() && dir("reused").exists());

    // Offline, nothing is known to be merged.
    env.wb(&root)
        .args(["clean", "--offline"])
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stderr(contains("nothing to clean"));
}

#[test]
fn clean_only_trusts_a_plan_for_its_own_repo() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix api");
    let web = env.upstream("web");
    env.wb(&root)
        .args(["repo", "add", web.to_str().unwrap()])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-api"])
        .assert()
        .success();
    // The same branch name in another repo, which the plan doesn't name.
    env.wb(&root)
        .args(["worktree", "new", "web", "fix"])
        .assert()
        .success();
    let other = root.join("worktrees/web/fix");
    commit(&env, &other, "w.txt", None);
    env.git(&other, &["push", "-q", "-u", "origin", "HEAD"]);
    assert!(read(&plan).contains("repo: app"));

    env.wb(&root)
        .args(["plan", "done", "fix-api"])
        .assert()
        .success();
    env.wb(&root)
        .args(["clean", "--offline"])
        .assert()
        .success()
        .stdout(contains("worktrees/web/fix").not());
    assert!(other.exists());
    // Nor does status say the plan owns it.
    let rows = env.json(&root, &["status", "--json", "--offline"])["worktrees"].clone();
    let web = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "worktrees/web/fix")
        .unwrap();
    assert_eq!(web["plan"], serde_json::Value::Null, "{rows}");
}

#[test]
fn clean_finds_merged_branches_after_the_remote_deleted_them() {
    let env = Env::new();
    let (root, _) = workspace_with_plan(&env, "Unused");
    env.wb(&root)
        .args(["worktree", "new", "app", "merged"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/merged");
    commit(&env, &worktree, "m.txt", None);
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    // Merged with a merge commit, then the remote branch is deleted, as GitHub does.
    env.git(&worktree, &["push", "-q", "origin", "HEAD:main"]);
    env.git(
        &worktree,
        &["push", "-q", "origin", "--delete", "tester/merged"],
    );
    env.git(&root.join("repos/app"), &["fetch", "-q", "--prune"]);

    env.wb(&root)
        .args(["clean", "--offline"])
        .assert()
        .success()
        .stdout(contains("worktrees/app/merged"));
    assert!(!worktree.exists());
}

#[test]
fn concurrent_notes_all_land_in_the_log() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Busy");
    let children: Vec<_> = (0..12)
        .map(|i| {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_wb"));
            cmd.current_dir(&root)
                .env_clear()
                .envs(env.vars())
                .args(["plan", "note", "busy", &format!("entry {i}")])
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let text = read(&plan);
    for i in 0..12 {
        assert!(
            text.contains(&format!("): entry {i}\n")),
            "entry {i} is missing:\n{text}"
        );
    }
}

#[test]
fn notes_work_on_a_plan_without_frontmatter() {
    let env = Env::new();
    let root = env.workspace("demo");
    let plan = root.join("notes/plans/2026-01-01-loose.md");
    fs::write(&plan, "# Loose\n\nJust notes.\n").unwrap();
    env.wb(&root)
        .args(["plan", "note", "loose", "Tried X"])
        .assert()
        .success();
    assert!(read(&plan).contains("## Progress log\n\n- "));
    assert!(read(&plan).contains("(Test): Tried X\n"));
}

#[test]
fn plans_and_the_template_are_never_read_through_symlinks() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let root = env.workspace("demo");
    let outside = env.path().join("outside.md");
    fs::write(&outside, "---\nstatus: active\n---\n# Secret\n").unwrap();
    let plans = root.join("notes/plans");
    symlink(&outside, plans.join("2026-01-01-linked.md")).unwrap();
    env.wb(&root)
        .args(["plan", "show", "linked"])
        .assert()
        .failure()
        .stderr(contains("symlink"));
    env.wb(&root)
        .args(["plan", "ls", "--all"])
        .assert()
        .success()
        .stdout(contains("Secret").not());

    fs::remove_file(plans.join("2026-01-01-linked.md")).unwrap();
    fs::remove_file(plans.join("TEMPLATE.md")).unwrap();
    symlink(&outside, plans.join("TEMPLATE.md")).unwrap();
    env.wb(&root)
        .args(["plan", "new", "Anything"])
        .assert()
        .failure()
        .stderr(contains("symlink"));
}

#[test]
fn inside_a_worktree_the_plan_argument_is_optional() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/fix-login");
    env.wb(&worktree)
        .args(["plan", "note", "Found the bug; next: a test"])
        .assert()
        .success()
        .stderr(contains("fix-login.md"));
    assert!(read(&plan).contains("Found the bug; next: a test"));
    env.wb(&worktree)
        .args(["plan", "show"])
        .assert()
        .success()
        .stdout(contains("# Fix login"));
    // Outside a worktree a plan claims, it says what to do.
    env.wb(&root)
        .args(["plan", "note", "Where does this go?"])
        .assert()
        .failure()
        .stderr(contains("say which plan"));
}

#[test]
fn plan_note_says_how_to_commit_the_plan() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let name = plan.file_name().unwrap().to_str().unwrap();
    env.wb(&root)
        .args(["plan", "note", "fix-login", "Found the bug"])
        .assert()
        .success()
        .stderr(contains(format!(
            "git -C \"$(wb root)\" add -- notes/plans/{name}"
        )))
        // The note says what changed: no placeholder to paste by mistake.
        .stderr(contains("-m 'plan: fix-login: Found the bug'"));
}

#[test]
fn plan_note_commit_hints_cut_long_entries_at_a_word() {
    let env = Env::new();
    let (root, _) = workspace_with_plan(&env, "Fix login");
    env.wb(&root)
        .args([
            "plan",
            "note",
            "fix-login",
            "Stub GET /payments/health behind the auth verify middleware; next: tests",
        ])
        .assert()
        .success()
        .stderr(contains(
            "-m 'plan: fix-login: Stub GET /payments/health behind the auth verify…'",
        ));
}

#[test]
fn with_one_open_plan_the_error_names_it() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    // Named, not assumed: a note in the wrong plan is worse than a second try.
    env.wb(&root)
        .args(["plan", "note", "Where does this go?"])
        .assert()
        .failure()
        .stderr(contains("the only open plan is fix-login"));
    assert!(!read(&plan).contains("Where does"));
}

#[test]
fn a_mistyped_plan_name_gets_a_suggestion() {
    let env = Env::new();
    let (root, _) = workspace_with_plan(&env, "Fix login");
    env.wb(&root)
        .args(["plan", "show", "fix-logn"])
        .assert()
        .failure()
        .stderr(contains("did you mean `fix-login`"));
}

#[test]
fn starting_a_task_says_the_next_step_and_marks_the_plan_active() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["plan", "new", "Fix login"])
        .assert()
        .success()
        .stderr(contains("wb worktree new app <topic> --plan fix-login"));
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success()
        .stderr(contains("marked it active"));
    env.wb(&root)
        .args(["plan", "show", "fix-login"])
        .assert()
        .success()
        .stdout(contains("status: active"));
    // Only drafts: a blocked plan stays blocked.
    let blocked = new_plan(&env, &root, "Blocked one");
    let text = read(&blocked).replacen("status: draft", "status: blocked", 1);
    fs::write(&blocked, text).unwrap();
    env.wb(&root)
        .args(["worktree", "new", "app", "other", "--plan", "blocked-one"])
        .assert()
        .success()
        .stderr(contains("marked it active").not());
    assert!(read(&blocked).contains("status: blocked"));
}

#[test]
fn a_plan_name_without_a_message_is_an_error() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", "fix-login"])
        .assert()
        .success();
    let before = read(&plan);
    env.wb(&root.join("worktrees/app/fix-login"))
        .args(["plan", "note", "fix-login"])
        .assert()
        .failure()
        .stderr(contains("the log entry is missing"));
    assert_eq!(read(&plan), before);
}

#[test]
fn the_suggested_plan_name_is_unambiguous() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    new_plan(&env, &root, "Urgent fix login");
    let output = env
        .wb(&root)
        .args(["plan", "new", "Fix login"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let suggested = stderr
        .lines()
        .find_map(|line| line.split("--plan ").nth(1))
        .and_then(|rest| rest.split('`').next())
        .unwrap()
        .to_owned();
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login", "--plan", &suggested])
        .assert()
        .success();
}

#[test]
fn plan_set_changes_fields_without_hand_edits() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    env.wb(&root)
        .args([
            "plan",
            "set",
            "fix-login",
            "status=active",
            "owner=claude",
            "waiting_on=review",
        ])
        .assert()
        .success()
        .stderr(contains("status=active"));
    let text = read(&plan);
    // Comments survive, like with every plan edit.
    assert!(text.contains("status: active           # draft"), "{text}");
    assert!(text.contains("owner: claude"), "{text}");
    assert!(text.contains("waiting_on: review"), "{text}");
    env.wb(&root)
        .args(["plan", "set", "fix-login", "waiting_on="])
        .assert()
        .success();
    assert!(read(&plan).contains("waiting_on:  "), "{}", read(&plan));

    for (args, expected) in [
        (vec!["fix-login", "status=done"], "wb plan done"),
        (
            vec!["fix-login", "status=finished"],
            "draft, active, or blocked",
        ),
        (
            vec!["fix-login", "colour=red"],
            "status, owner, waiting_on, task, pr",
        ),
        (vec!["fix-login"], "key=value"),
    ] {
        let mut all = vec!["plan", "set"];
        all.extend(args);
        env.wb(&root)
            .args(&all)
            .assert()
            .failure()
            .stderr(contains(expected));
    }
}

#[test]
fn plan_set_pr_records_the_worktrees_pull_request() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    for topic in ["one", "two"] {
        env.wb(&root)
            .args(["worktree", "new", "app", topic, "--plan", "fix-login"])
            .assert()
            .success();
    }
    // Two worktrees: from the root, it can't tell which.
    env.wb(&root)
        .args(["plan", "set", "fix-login", "pr=https://example.com/pr/1"])
        .assert()
        .failure()
        .stderr(contains("inside the worktree"));
    env.wb(&root.join("worktrees/app/two"))
        .args(["plan", "set", "pr=https://example.com/pr/2"])
        .assert()
        .success();
    let parsed = env.json(&root, &["plan", "show", "fix-login", "--json"]);
    assert_eq!(
        parsed["repos"][1]["pr"],
        "https://example.com/pr/2",
        "{}",
        read(&plan)
    );
    assert!(parsed["repos"][0]["pr"].is_null());
}

#[test]
fn plan_step_checks_off_steps() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let text = read(&plan).replace(
        "- [ ] First step",
        "- [ ] Write a test\n- [ ] Fix the parser\n- [ ] Write docs",
    );
    fs::write(&plan, text).unwrap();
    env.wb(&root)
        .args(["plan", "step", "fix-login", "2"])
        .assert()
        .success()
        .stderr(contains("checked off \"Fix the parser\""));
    env.wb(&root)
        .args(["plan", "step", "fix-login", "docs"])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "step", "fix-login", "parser", "--undo"])
        .assert()
        .success();
    let text = read(&plan);
    assert!(
        text.contains("- [ ] Write a test\n- [ ] Fix the parser\n- [x] Write docs"),
        "{text}"
    );
    for (step, expected) in [
        ("e", "matches 2 steps"),
        ("9", "has 3 steps"),
        ("nope", "no step"),
    ] {
        env.wb(&root)
            .args(["plan", "step", "fix-login", step])
            .assert()
            .failure()
            .stderr(contains(expected));
    }
}

#[test]
fn plan_done_clears_waiting_on_and_mentions_open_steps() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    env.wb(&root)
        .args(["plan", "set", "fix-login", "waiting_on=review"])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "done", "fix-login"])
        .assert()
        .success()
        .stderr(contains("1 open step").and(contains("First step")));
    let parsed = env.json(&root, &["plan", "show", "fix-login", "--json"]);
    assert!(parsed["waiting_on"].is_null(), "{}", read(&plan));
}

#[test]
fn plan_set_pr_finds_an_entry_written_by_hand() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix"])
        .assert()
        .success();
    // An entry written by hand, with the branch only.
    let text = read(&plan).replace(
        "  - repo: <repo>\n    branch: <branch>\n    worktree: worktrees/<repo>/<topic>\n",
        "  - branch: tester/fix\n",
    );
    fs::write(&plan, text).unwrap();
    env.wb(&root.join("worktrees/app/fix"))
        .args(["plan", "set", "pr=https://example.com/pr/9"])
        .assert()
        .success();
    let parsed = env.json(&root, &["plan", "show", "fix-login", "--json"]);
    assert_eq!(
        parsed["repos"][0]["pr"],
        "https://example.com/pr/9",
        "{}",
        read(&plan)
    );
}

#[test]
fn step_numbers_match_what_show_prints() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let text = read(&plan).replace(
        "- [ ] First step",
        "- [x] Done already\n- [ ] Next up\n- [ ] Later",
    );
    fs::write(&plan, text).unwrap();
    env.wb(&root)
        .args(["plan", "show", "fix-login"])
        .assert()
        .success()
        .stdout(contains("2. [ ] Next up").and(contains("3. [ ] Later")));
    let parsed = env.json(&root, &["plan", "show", "fix-login", "--json"]);
    assert_eq!(parsed["steps"][0]["number"], 1);
    assert_eq!(parsed["steps"][0]["done"], true);
    // A step that's already checked off is an error, not a silent no-op.
    env.wb(&root)
        .args(["plan", "step", "fix-login", "1"])
        .assert()
        .failure()
        .stderr(contains("already checked off"));
    // Text matches the open steps first: "done" is in a done step and an open one.
    let text = read(&plan).replace("- [ ] Later", "- [ ] Done later");
    fs::write(&plan, text).unwrap();
    env.wb(&root)
        .args(["plan", "step", "fix-login", "done"])
        .assert()
        .success()
        .stderr(contains("checked off \"Done later\""));
}

#[test]
fn a_plan_can_be_named_by_the_worktree_it_claims() {
    let env = Env::new();
    let (root, _) = workspace_with_plan(&env, "Fix the rounding bug in invoice totals");
    env.wb(&root)
        .args([
            "worktree",
            "new",
            "app",
            "fix-rounding",
            "--plan",
            "rounding",
        ])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "show", "fix-rounding"])
        .assert()
        .success()
        .stdout(contains("# Fix the rounding bug in invoice totals"));
}

#[test]
fn plan_step_checks_off_several_steps() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let text = read(&plan).replace("- [ ] First step", "- [ ] One\n- [ ] Two\n- [ ] Three");
    fs::write(&plan, text).unwrap();
    env.wb(&root)
        .args(["plan", "step", "fix-login", "1", "3"])
        .assert()
        .success();
    assert!(
        read(&plan).contains("- [x] One\n- [ ] Two\n- [x] Three"),
        "{}",
        read(&plan)
    );
}

#[test]
fn several_text_steps_in_a_worktree_stay_in_its_plan() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let text = read(&plan).replace(
        "- [ ] First step",
        "- [ ] Fix the parser\n- [ ] Fix the lexer",
    );
    fs::write(&plan, text).unwrap();
    new_plan(&env, &root, "Rewrite parser");
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    env.wb(&root.join("worktrees/app/fix"))
        .args(["plan", "step", "parser", "lexer"])
        .assert()
        .success();
    assert!(
        read(&plan).contains("- [x] Fix the parser\n- [x] Fix the lexer"),
        "{}",
        read(&plan)
    );
}

#[test]
fn naming_a_plan_by_its_worktree_prefers_open_plans() {
    let env = Env::new();
    let (root, _) = workspace_with_plan(&env, "Old rounding work");
    env.wb(&root)
        .args([
            "worktree",
            "new",
            "app",
            "fix-rounding",
            "--plan",
            "old-rounding",
        ])
        .assert()
        .success();
    env.wb(&root)
        .args(["plan", "done", "old-rounding"])
        .assert()
        .success();
    new_plan(&env, &root, "New rounding work");
    let new = fs::read_dir(root.join("notes/plans"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with("new-rounding-work.md"))
        .unwrap();
    fs::write(
        &new,
        read(&new)
            .replace("repo: <repo>", "repo: app")
            .replace("branch: <branch>", "branch: tester/fix-rounding")
            .replace(
                "worktree: worktrees/<repo>/<topic>",
                "worktree: worktrees/app/fix-rounding",
            ),
    )
    .unwrap();
    env.wb(&root)
        .args(["plan", "show", "fix-rounding"])
        .assert()
        .success()
        .stdout(contains("# New rounding work"));
}

#[test]
fn plan_new_fills_in_your_name_to_claim_it() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["plan", "new", "Fix login"])
        .env("WORKBAY_AUTHOR", "claude")
        .assert()
        .success()
        .stderr(contains("owner=claude"));
}
