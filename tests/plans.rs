//! The plan log, plan lifecycle, plans claiming worktrees, and `wb clean`.

mod support;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

/// A workspace with `app` cloned and a plan titled `title`. Returns the root and the
/// plan's path.
fn workspace_with_plan(env: &Env, title: &str) -> (PathBuf, PathBuf) {
    let root = env.workspace("demo");
    let upstream = env.upstream("app");
    env.wb(&root)
        .args(["repo", "add", upstream.to_str().unwrap()])
        .assert()
        .success();
    let plan = new_plan(env, &root, title);
    (root, plan)
}

fn new_plan(env: &Env, root: &Path, title: &str) -> PathBuf {
    let output = env.wb(root).args(["plan", "new", title]).output().unwrap();
    assert!(output.status.success());
    PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
}

fn json(env: &Env, root: &Path, args: &[&str]) -> serde_json::Value {
    let output = env.wb(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "wb {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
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

fn write_config(env: &Env, text: &str) {
    fs::write(env.config_dir().join("config.toml"), text).unwrap();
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
    assert!(
        log.contains(": Plan created.\n- ")
            && log.contains(" (claude): Found the bug\n")
            && log.contains(" (codex): Fixed it\n  next: tests\n")
            && log.contains(" (Test): Reviewed\n\n## Open questions"),
        "{log}"
    );

    let shown = json(&env, &root, &["plan", "show", "fix-login", "--json"]);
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
                .and(contains("- [ ] First step"))
                .and(contains("latest 2 of 4"))
                .and(contains("(Test): Reviewed"))
                .and(contains("Found the bug").not()),
        );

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
}

#[test]
fn plan_done_logs_runs_hooks_and_reminds_about_the_outcome() {
    let env = Env::new();
    let (root, plan) = workspace_with_plan(&env, "Fix login");
    let hook_log = env.path().join("hook.log");
    write_config(
        &env,
        &format!(
            "[hooks]\npost_plan_done = [\"echo \\\"$WORKBAY_PLAN $WORKBAY_PLAN_STATUS\\\" > {}\"]\n",
            hook_log.display()
        ),
    );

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
    let rows = json(&env, &root, &["status", "--json", "--offline"]);
    assert!(
        rows[1]["plan"]
            .as_str()
            .unwrap()
            .ends_with("fix-login.md (draft)"),
        "{rows}"
    );

    // A second worktree is appended; a missing plan fails before anything is created.
    env.wb(&root)
        .args(["wt", "new", "app", "fix-login-2", "--plan", "fix-login"])
        .assert()
        .success();
    let repos = json(&env, &root, &["plan", "show", "fix-login", "--json"])["repos"].clone();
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
    write_config(
        &env,
        &format!(
            "[hooks]\npost_clean = [\"printf '%s' \\\"$WORKBAY_REMOVED\\\" > {}\"]\n",
            hook_log.display()
        ),
    );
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
            "worktrees/app/fix-login: 1 commit(s) newer than the last progress log entry",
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
        .stderr(
            contains("would remove worktrees/app/merged (its branch is merged into main)").and(
                contains("1 commit(s) newer than the last progress log entry"),
            ),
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
                .and(contains("removed 2 worktree(s)")),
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
    use std::os::unix::fs::PermissionsExt as _;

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

    let gh = env.path().join("fake-gh");
    let mut cases = String::new();
    for (name, pr, sha) in [
        ("squashed", 8, &squashed_pr),
        ("behind", 9, &behind_pr),
        ("moved", 10, &moved_pr),
        ("reused", 11, &reused_pr),
    ] {
        let _ = writeln!(
            cases,
            "    b[0-9]*=tester/{name}) echo \"${{arg%%=*}} #{pr} MERGED {sha}\" ;;"
        );
    }
    fs::write(
        &gh,
        format!(
            "#!/bin/sh\n\
             [ \"$1\" = --version ] && exit 0\n\
             [ \"$1 $2\" = \"api graphql\" ] || exit 1\n\
             for arg in \"$@\"; do\n\
               case \"$arg\" in\n\
             {cases}\
                 b[0-9]*=*) echo \"${{arg%%=*}} -\" ;;\n\
               esac\n\
             done\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();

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
