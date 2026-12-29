//! Repos, worktrees, plans, status, and navigation.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

/// A workspace with `app` cloned, a gitignored `.env` and an untracked `.env.example` in
/// the main clone, and a worktree for `tester/fix-login`.
fn workspace_with_worktree(env: &Env) -> PathBuf {
    let root = env.workspace("demo");
    let upstream = env.upstream("app");
    env.wb(&root)
        .args([
            "repo",
            "add",
            upstream.to_str().unwrap(),
            "--why",
            "the product",
        ])
        .assert()
        .success()
        .stderr(contains("default branch: main"));
    fs::write(root.join("repos/app/.env"), "SECRET=1\n").unwrap();
    fs::write(root.join("repos/app/.env.example"), "SECRET=\n").unwrap();
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login"])
        .assert()
        .success()
        .stdout(contains("worktrees/app/fix-login"))
        .stderr(contains("created worktree for tester/fix-login"))
        .stderr(contains("copied .env"));
    root
}

#[test]
fn new_worktrees_get_the_prefix_and_ignored_env_files() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    let manifest = read(&root.join("workbay.toml"));
    assert!(manifest.contains("name = \"app\""), "{manifest}");
    assert!(manifest.contains("why = \"the product\""), "{manifest}");
    let worktree = root.join("worktrees/app/fix-login");
    assert_eq!(
        env.git(&worktree, &["branch", "--show-current"]).trim(),
        "tester/fix-login"
    );
    assert_eq!(read(&worktree.join(".env")), "SECRET=1\n");
    assert!(
        !worktree.join(".env.example").exists(),
        "copied a file git doesn't ignore"
    );
    // `wt` is an alias for `worktree`.
    env.wb(&root)
        .args(["wt", "ls"])
        .assert()
        .success()
        .stdout(contains("tester/fix-login"));
    assert_eq!(
        env.json(&root, &["worktree", "ls", "--json"])["worktrees"],
        serde_json::json!([{
            "repo": "app",
            "branch": "tester/fix-login",
            "path": "worktrees/app/fix-login",
            "plan": null
        }])
    );
}

#[test]
fn status_and_brief_show_which_plan_owns_a_worktree() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    let plan_path = PathBuf::from(env.stdout(&root, &["plan", "new", "Fix login"]).trim());
    let plan = read(&plan_path).replace(
        "worktree: worktrees/<repo>/<topic>",
        "worktree: worktrees/app/fix-login",
    );
    fs::write(&plan_path, plan).unwrap();

    let rows = env.json(&root, &["status", "--json"])["worktrees"].clone();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["main_clone"], true);
    assert_eq!(rows[1]["branch"], "tester/fix-login");
    assert_eq!(rows[1]["path"], "worktrees/app/fix-login");
    assert!(
        rows[1]["plan"]
            .as_str()
            .unwrap()
            .ends_with("fix-login.md (draft)"),
        "{rows:?}"
    );

    env.wb(&root)
        .arg("brief")
        .assert()
        .success()
        .stdout(contains("Open plans"))
        .stdout(contains("Fix login"))
        .stdout(contains("worktrees/app/fix-login"));
}

#[test]
fn removing_worktrees_and_repos_refuses_to_lose_work() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    let worktree = root.join("worktrees/app/fix-login");

    fs::write(worktree.join("scratch.txt"), "wip\n").unwrap();
    env.wb(&root)
        .args(["worktree", "rm", "app", "fix-login"])
        .assert()
        .failure()
        .stderr(contains("1 uncommitted change"));
    fs::remove_file(worktree.join("scratch.txt")).unwrap();
    fs::write(worktree.join("README.md"), "changed\n").unwrap();
    env.git(&worktree, &["commit", "-qam", "local work"]);
    // By branch name this time.
    env.wb(&root)
        .args(["worktree", "rm", "app", "tester/fix-login"])
        .assert()
        .failure()
        .stderr(contains("not on any remote"));
    env.wb(&root)
        .args(["worktree", "rm", "app", "tester/fix-login", "--force"])
        .assert()
        .success()
        .stderr(contains("kept local branch tester/fix-login"));
    assert!(!worktree.exists());

    // First the untracked file in the main clone blocks removal, then the unpushed branch.
    env.wb(&root)
        .args(["repo", "rm", "app"])
        .assert()
        .failure()
        .stderr(contains("uncommitted change"));
    fs::remove_file(root.join("repos/app/.env.example")).unwrap();
    env.wb(&root)
        .args(["repo", "rm", "app"])
        .assert()
        .failure()
        .stderr(contains("not on any remote"));
    env.wb(&root)
        .args(["repo", "rm", "app", "--force"])
        .assert()
        .success();
    assert!(!root.join("repos/app").exists());
    assert!(!read(&root.join("workbay.toml")).contains("name = \"app\""));
}

#[test]
fn existing_remote_branches_are_tracked_without_a_prefix() {
    let env = Env::new();
    let upstream = env.upstream("app");
    let root = env.workspace_with_repo(&upstream, &[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "feature/x"])
        .assert()
        .success()
        .stdout(contains("worktrees/app/feature-x"));
    let worktree = root.join("worktrees/app/feature-x");
    assert_eq!(
        env.git(&worktree, &["branch", "--show-current"]).trim(),
        "feature/x"
    );
    assert_eq!(
        env.git(&worktree, &["rev-parse", "--abbrev-ref", "@{upstream}"])
            .trim(),
        "origin/feature/x"
    );
    env.wb(&root)
        .args(["worktree", "new", "app", "feature/x"])
        .assert()
        .failure()
        .stderr(contains("already exists"));
}

#[test]
fn worktree_install_commands_follow_config_and_flags() {
    let env = Env::new();
    env.write_config(
        "[worktree]\ninstall_commands = [{ lockfile = \"README.md\", run = \"echo installed > installed.txt\" }]\n",
    );
    let upstream = env.upstream("app");
    let root = env.workspace_with_repo(&upstream, &[]);

    env.wb(&root)
        .args(["worktree", "new", "app", "one"])
        .assert()
        .success()
        .stderr(contains(
            "run `echo installed > installed.txt` in the worktree",
        ));
    assert!(!root.join("worktrees/app/one/installed.txt").exists());

    env.wb(&root)
        .args(["worktree", "new", "app", "two", "--install"])
        .assert()
        .success();
    assert_eq!(
        read(&root.join("worktrees/app/two/installed.txt")),
        "installed\n"
    );
}

#[test]
fn pr_worktrees_need_gh() {
    let env = Env::new();
    let upstream = env.upstream("app");
    let root = env.workspace_with_repo(&upstream, &[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "--pr", "7"])
        .assert()
        .failure()
        .stderr(contains("needs the GitHub CLI"));
}

#[test]
fn sync_clones_missing_repos_and_reports_unknown_ones() {
    let env = Env::new();
    let upstream = env.upstream("app");
    let root = env.workspace_with_repo(&upstream, &[]);
    fs::remove_dir_all(root.join("repos/app")).unwrap();
    env.git(
        &root.join("repos"),
        &["clone", "-q", upstream.to_str().unwrap(), "stray"],
    );

    env.wb(&root)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("app: cloned"))
        .stderr(contains("repos/stray isn't in workbay.toml"));
    env.wb(&root)
        .args(["sync", "app"])
        .assert()
        .success()
        .stderr(contains("app: fetched"));
    env.wb(&root)
        .args(["sync", "nope"])
        .assert()
        .failure()
        .stderr(contains("isn't in workbay.toml"));
}

#[test]
fn repo_names_cant_reach_outside_repos() {
    let env = Env::new();
    let root = env.workspace("demo");
    let victim = env.path().join("victim");
    fs::create_dir_all(&victim).unwrap();
    fs::write(victim.join("keep.txt"), "keep\n").unwrap();

    for args in [
        &["repo", "rm", "../../victim"][..],
        &["repo", "rm", "..", "--force"],
        &["worktree", "new", "..", "topic"],
        &["worktree", "ls", ".."],
        &["worktree", "rm", "..", "topic"],
    ] {
        env.wb(&root)
            .args(args)
            .assert()
            .failure()
            .stderr(contains("repo name"));
    }
    assert_eq!(read(&victim.join("keep.txt")), "keep\n");
    assert!(root.join("workbay.toml").exists());
    assert!(!root.join("topic").exists());
}

#[test]
fn sync_refuses_unsafe_manifest_entries() {
    let env = Env::new();
    let root = env.workspace("demo");
    let upstream = env.upstream("app");
    let manifest = read(&root.join("workbay.toml"));

    fs::write(
        root.join("workbay.toml"),
        format!(
            "{manifest}\n[[repo]]\nname = \"../escape\"\nurl = {:?}\n",
            upstream.display().to_string()
        ),
    )
    .unwrap();
    env.wb(&root)
        .arg("sync")
        .assert()
        .failure()
        .stderr(contains("repo name '../escape'"));
    assert!(!root.join("escape").exists());

    fs::write(
        root.join("workbay.toml"),
        format!("{manifest}\n[[repo]]\nname = \"evil\"\nurl = \"--upload-pack=touch pwned\"\n"),
    )
    .unwrap();
    env.wb(&root)
        .arg("sync")
        .assert()
        .failure()
        .stderr(contains("starts with '-'"));
    assert!(!root.join("repos/evil").exists());
}

#[test]
fn plans_are_created_from_the_template_and_listed() {
    let env = Env::new();
    let root = env.workspace("demo");
    let path = PathBuf::from(
        env.stdout(
            &root,
            &[
                "plan",
                "new",
                "Ship the thing!",
                "--task",
                "https://tracker.example/T-9",
            ],
        )
        .trim(),
    );
    assert!(
        path.to_string_lossy().ends_with("-ship-the-thing.md"),
        "{path:?}"
    );
    env.wb(&root)
        .args(["plan", "ls"])
        .assert()
        .success()
        .stdout(
            contains("ship-the-thing.md")
                .and(contains("draft"))
                .and(contains("Ship the thing!")),
        );
    let text = read(&path);
    assert!(text.contains("task: https://tracker.example/T-9"), "{text}");
    assert!(!text.contains("YYYY-MM-DD"), "{text}");

    let plans = env.json(&root, &["plan", "ls", "--json"]);
    let plan = &plans["plans"].as_array().unwrap()[0];
    assert!(
        plan["path"]
            .as_str()
            .unwrap()
            .ends_with("ship-the-thing.md"),
        "{plan}"
    );
    assert_eq!(plan["title"], "Ship the thing!");
    assert_eq!(plan["status"], "draft");
    assert_eq!(plan["task"], "https://tracker.example/T-9");
    assert_eq!(plan["problem"], serde_json::Value::Null);
    env.wb(&root)
        .args(["plan", "new", "Ship the thing!"])
        .assert()
        .failure()
        .stderr(contains("already exists"));
}

#[test]
fn cd_hands_the_target_to_shell_integration() {
    let env = Env::new();
    let root = env.workspace("demo");
    let cd_file = env.path().join("cd-target");
    env.wb(&root.join("notes"))
        .arg("cd")
        .env("WORKBAY_CD_FILE", &cd_file)
        .assert()
        .success()
        .stdout(contains(root.to_str().unwrap()));
    assert_eq!(read(&cd_file), root.display().to_string());
    env.wb(&root)
        .args(["cd", "notes/plans"])
        .assert()
        .success()
        .stdout(contains("notes/plans"));
    env.wb(&root).args(["cd", "nope"]).assert().failure();

    env.wb(&env.path())
        .args(["init", "moved"])
        .env("WORKBAY_CD_FILE", &cd_file)
        .assert()
        .success();
    assert_eq!(
        read(&cd_file),
        env.path().join("moved").display().to_string()
    );
}

#[test]
fn shell_init_scripts_parse() {
    let env = Env::new();
    for shell in ["bash", "zsh"] {
        let output = env
            .wb(&env.path())
            .args(["shell-init", shell])
            .output()
            .unwrap();
        assert!(output.status.success());
        let script = env.path().join(format!("init.{shell}"));
        fs::write(&script, &output.stdout).unwrap();
        match std::process::Command::new(shell)
            .arg("-n")
            .arg(&script)
            .status()
        {
            Ok(status) => assert!(status.success(), "{shell} can't parse its init script"),
            // Not a failure, but say so: the check didn't run.
            Err(err) => eprintln!("SKIPPED: {shell} init script not checked ({shell}: {err})"),
        }
    }
    env.wb(&env.path())
        .args(["shell-init", "fish"])
        .assert()
        .success()
        .stdout(contains("function wb"));
    env.wb(&env.path())
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(contains("#compdef wb"));
}

#[test]
fn unknown_commands_run_plugins_from_path() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.script("wb-hello", "echo \"hello $1 from $WORKBAY_ROOT\"\nexit 3\n");
    env.wb(&root)
        .args(["hello", "world"])
        .assert()
        .code(3)
        .stdout(contains(format!("hello world from {}", root.display())));
    env.wb(&root)
        .arg("nope")
        .assert()
        .failure()
        .stderr(contains("no `wb-nope` on your PATH"));
}

#[test]
fn the_example_open_plugin_finds_repos_and_worktrees() {
    use std::path::Path;

    let env = Env::new();
    let root = workspace_with_worktree(&env);
    // `gh pr view` succeeds only when FAKE_PR_URL is set, like a branch with an open
    // pull request.
    env.fake_gh(&[]);
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
    let path = format!("{}:{}", plugins.display(), env.search_path());
    let open = |dir: &Path| {
        let mut cmd = env.wb(dir);
        cmd.arg("open").env("PATH", &path);
        cmd
    };

    let repo = root.join("repos/app");
    open(&root)
        .args(["app", "--print"])
        .assert()
        .success()
        .stdout(format!("gh browse --no-browser in {}\n", repo.display()));
    open(&root)
        .args(["app/fix-login", "--print"])
        .assert()
        .success()
        .stdout(contains("gh browse --branch tester/fix-login --no-browser"));
    open(&root.join("worktrees/app/fix-login/"))
        .arg("--print")
        .env("FAKE_PR_URL", "https://github.com/acme/app/pull/7")
        .assert()
        .success()
        .stdout("https://github.com/acme/app/pull/7\n");
    open(&root)
        .arg("--print")
        .assert()
        .failure()
        .stderr(contains("not in a repo or worktree"));
    open(&root)
        .arg("nope")
        .assert()
        .failure()
        .stderr(contains("no repo or worktree there"));
    open(&env.path())
        .assert()
        .failure()
        .stderr(contains("inside a workbay workspace"));
}

#[test]
fn copied_env_files_never_go_through_symlinks() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let root = env.workspace("demo");
    let upstream = env.upstream("app");
    let source = env.path().join("app-src");
    let outside = env.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(source.join("config")).unwrap();
    fs::write(source.join("config/app.toml"), "x = 1\n").unwrap();
    env.git(&source, &["add", "config"]);
    env.git(&source, &["commit", "-qm", "config dir"]);
    env.git(&source, &["checkout", "-qb", "evil"]);
    env.git(&source, &["rm", "-rq", "config"]);
    symlink(&outside, source.join("config")).unwrap();
    env.git(&source, &["add", "config"]);
    env.git(&source, &["commit", "-qm", "config is a symlink"]);
    env.git(
        &source,
        &["push", "-q", upstream.to_str().unwrap(), "main", "evil"],
    );

    env.wb(&root)
        .args(["repo", "add", upstream.to_str().unwrap()])
        .assert()
        .success();
    fs::write(root.join("repos/app/config/.env"), "SECRET=1\n").unwrap();
    env.wb(&root)
        .args(["worktree", "new", "app", "evil"])
        .assert()
        .success()
        .stderr(contains("didn't copy config/.env"));
    assert!(!outside.join(".env").exists());
}

#[test]
fn new_worktrees_start_from_the_last_fetch_when_fetching_fails() {
    let env = Env::new();
    let upstream = env.upstream("app");
    let root = env.workspace_with_repo(&upstream, &[]);
    fs::rename(&upstream, env.path().join("moved.git")).unwrap();

    env.wb(&root)
        .args(["worktree", "new", "app", "offline"])
        .assert()
        .success()
        .stderr(contains("couldn't fetch app"))
        .stderr(contains("origin/main as of the last fetch"));
    assert_eq!(
        env.git(
            &root.join("worktrees/app/offline"),
            &["branch", "--show-current"]
        )
        .trim(),
        "tester/offline"
    );
}

#[test]
fn status_looks_up_pull_requests_once_per_repo() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    env.wb(&root)
        .args(["worktree", "new", "app", "other"])
        .assert()
        .success();
    let gh = env.fake_gh(&[("tester/fix-login", "#7 OPEN")]);

    let output = env
        .wb(&root)
        .args(["status", "--json"])
        .env("WORKBAY_GH", &gh)
        .output()
        .unwrap();
    assert!(output.status.success());
    let rows: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let pr = |branch: &str| {
        rows["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["branch"] == branch)
            .map(|row| row["pull_request"].clone())
            .unwrap()
    };
    assert_eq!(pr("tester/fix-login"), "#7 OPEN");
    assert_eq!(pr("tester/other"), "-");
    assert_eq!(pr("main"), serde_json::Value::Null);
    let queries = read(&env.gh_log())
        .lines()
        .filter(|call| call.starts_with("api graphql"))
        .count();
    assert_eq!(queries, 1, "one pull request query for the repo");
}

#[test]
fn repo_list_shows_each_repo_and_whether_it_is_cloned() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "list"])
        .assert()
        .success()
        .stderr(contains("no repos yet"));

    let upstream = env.upstream("app");
    env.wb(&root)
        .args([
            "repo",
            "add",
            upstream.to_str().unwrap(),
            "--why",
            "the product",
        ])
        .assert()
        .success();
    let stdout = env.stdout(&root, &["repo", "ls"]);
    let row = stdout
        .lines()
        .find(|line| line.starts_with("app "))
        .unwrap();
    assert_eq!(
        row.split_whitespace().collect::<Vec<_>>(),
        ["app", "main", "yes", "the", "product"],
        "{stdout}"
    );

    fs::remove_dir_all(root.join("repos/app")).unwrap();
    assert_eq!(
        env.json(&root, &["repo", "ls", "--json"])["repos"],
        serde_json::json!([{
            "name": "app",
            "url": upstream.display().to_string(),
            "default_branch": "main",
            "why": "the product",
            "cloned": false
        }])
    );
}

#[test]
fn root_prints_the_workspace_root_from_anywhere_inside() {
    let env = Env::new();
    let root = env.workspace("demo");
    assert_eq!(
        env.stdout(&root.join("notes/plans"), &["root"]),
        format!("{}\n", root.display())
    );
    // A directory up, as right after `wb init demo`: it says where the workspace is.
    env.wb(&env.path())
        .arg("root")
        .assert()
        .failure()
        .stderr(contains("there's one in demo: `cd demo`"));
}

#[test]
fn cd_suggests_a_close_name() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    for (typed, suggested) in [
        ("fix-logn", "`fix-login`"),
        ("ap", "`app`"),
        ("app/fix-logim", "`app/fix-login`"),
    ] {
        env.wb(&root)
            .args(["cd", typed])
            .assert()
            .failure()
            .stderr(contains(format!("did you mean {suggested}?")));
    }
    env.wb(&root)
        .args(["cd", "zzzzzz"])
        .assert()
        .failure()
        .stderr(contains("did you mean").not());

    // In two repos, a bare name is ambiguous: name both, never itself.
    env.wb(&root)
        .args(["repo", "add", env.upstream("api").to_str().unwrap()])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "api", "fix-login"])
        .assert()
        .success();
    env.wb(&root)
        .args(["cd", "fix-login"])
        .assert()
        .failure()
        .stderr(
            contains("`api/fix-login`")
                .and(contains("`app/fix-login`"))
                .and(contains("did you mean `fix-login`").not()),
        );
}

#[test]
fn cd_stays_inside_the_workspace() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    for target in ["..", "../..", "app/../..", "notes/../..", "app/../../.."] {
        env.wb(&root)
            .args(["cd", target])
            .assert()
            .failure()
            .stderr(contains("outside the workspace"));
    }
    // `..` that stays inside is fine.
    env.wb(&root)
        .args(["cd", "notes/../notes/plans"])
        .assert()
        .success();
}

#[test]
fn removing_a_worktree_says_whether_its_branch_was_merged() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    let worktree = root.join("worktrees/app/fix-login");
    // Pushed, but not merged into main.
    fs::write(worktree.join("README.md"), "changed\n").unwrap();
    env.git(&worktree, &["commit", "-qam", "work"]);
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    env.wb(&root)
        .args(["worktree", "rm", "app", "fix-login"])
        .assert()
        .success()
        .stderr(
            contains("deleted local branch tester/fix-login")
                .and(contains("origin/tester/fix-login"))
                .and(contains("not merged"))
                .and(contains("merged into").not()),
        );

    // Merged into main.
    env.wb(&root)
        .args(["worktree", "new", "app", "merged-one"])
        .assert()
        .success();
    let merged = root.join("worktrees/app/merged-one");
    fs::write(merged.join("b.txt"), "b\n").unwrap();
    env.git(&merged, &["add", "b.txt"]);
    env.git(&merged, &["commit", "-qm", "b"]);
    env.git(&merged, &["push", "-q", "origin", "HEAD:main"]);
    env.git(&root.join("repos/app"), &["fetch", "-q"]);
    env.wb(&root)
        .args(["worktree", "rm", "app", "merged-one"])
        .assert()
        .success()
        .stderr(contains(
            "deleted local branch tester/merged-one (merged into main)",
        ));
}

#[test]
fn repo_add_again_updates_the_reason() {
    let env = Env::new();
    let root = env.workspace("demo");
    let upstream = env.upstream("app");
    let url = upstream.to_str().unwrap();
    env.wb(&root)
        .args(["repo", "add", url])
        .assert()
        .success()
        .stderr(contains(format!("`wb repo add {url} --why")));
    env.wb(&root)
        .args(["repo", "add", url, "--why", "the product"])
        .assert()
        .success()
        .stderr(contains("updated the reason for app"));
    assert!(read(&root.join("workbay.toml")).contains("why = \"the product\""));
    // Without --why there's nothing to do; a different URL under the same name is refused.
    env.wb(&root)
        .args(["repo", "add", url])
        .assert()
        .failure()
        .stderr(contains("already in the workspace"));
    let other = env.upstream("other");
    env.wb(&root)
        .args([
            "repo",
            "add",
            other.to_str().unwrap(),
            "--name",
            "app",
            "--why",
            "x",
        ])
        .assert()
        .failure()
        .stderr(contains("already in the workspace with another URL"));
}

#[test]
fn sync_says_when_it_fast_forwarded() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    env.wb(&root)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("main is up to date"));
    let source = env.path().join("app-src");
    fs::write(source.join("new.txt"), "new\n").unwrap();
    env.git(&source, &["add", "new.txt"]);
    env.git(&source, &["commit", "-qm", "new"]);
    env.git(
        &source,
        &[
            "push",
            "-q",
            env.path().join("app.git").to_str().unwrap(),
            "main",
        ],
    );
    env.wb(&root)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("fast-forwarded main (1 commit)"));
}

#[test]
fn repo_add_tip_and_uncloned_entries() {
    let env = Env::new();
    let root = env.workspace("demo");
    let upstream = env.upstream("app");
    let url = upstream.to_str().unwrap();
    // Added under another name: the tip keeps the name.
    env.wb(&root)
        .args(["repo", "add", url, "--name", "app2"])
        .assert()
        .success()
        .stderr(contains(format!("`wb repo add {url} --name app2 --why")));
    // Listed in workbay.toml (by a teammate, say) but not cloned here: add clones it.
    fs::remove_dir_all(root.join("repos/app2")).unwrap();
    env.wb(&root)
        .args(["repo", "add", url, "--name", "app2", "--why", "the product"])
        .assert()
        .success()
        .stdout(contains("repos/app2"));
    assert!(root.join("repos/app2/.git").exists());
    assert!(read(&root.join("workbay.toml")).contains("why = \"the product\""));
}

#[test]
fn a_tag_named_like_the_branch_doesnt_make_it_merged() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    let worktree = root.join("worktrees/app/fix-login");
    fs::write(worktree.join("README.md"), "unpushed\n").unwrap();
    env.git(&worktree, &["commit", "-qam", "unpushed work"]);
    // A tag with the branch's name, on main.
    env.git(
        &root.join("repos/app"),
        &["tag", "tester/fix-login", "main"],
    );
    env.wb(&root)
        .args(["worktree", "rm", "app", "fix-login", "--force"])
        .assert()
        .success()
        .stderr(contains("kept local branch tester/fix-login"));
}

#[test]
fn cd_follows_a_symlinked_repos_directory() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let root = workspace_with_worktree(&env);
    // repos/ lives on another disk.
    let elsewhere = env.path().join("other-disk");
    fs::rename(root.join("repos"), &elsewhere).unwrap();
    symlink(&elsewhere, root.join("repos")).unwrap();
    env.wb(&root).args(["cd", "app"]).assert().success();
}

#[test]
fn the_branch_prefix_is_personal() {
    let env = Env::new();
    // The workspace's creator has the prefix `lead`.
    env.wb(&env.path())
        .args(["init", "demo"])
        .env("WORKBAY_BRANCH_PREFIX", "lead")
        .assert()
        .success();
    let root = env.path().join("demo");
    env.wb(&root)
        .args(["repo", "add", env.upstream("app").to_str().unwrap()])
        .assert()
        .success();
    // Shared files don't carry anyone's prefix.
    assert!(!read(&root.join("AGENTS.md")).contains("lead/"));
    assert!(!read(&root.join(".claude/settings.json")).contains("lead/"));

    // A teammate with their own prefix gets it, and doctor agrees.
    env.write_config("branch_prefix = \"alice\"\n");
    env.wb(&root)
        .args(["worktree", "new", "app", "task"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .success()
        .stderr(contains("alice/task"));
    let settings = read(&root.join("worktrees/app/task/.claude/settings.local.json"));
    assert!(
        settings.contains("Bash(git push origin alice/*)"),
        "{settings}"
    );
    assert!(!settings.contains("lead/"), "{settings}");
    env.wb(&root)
        .arg("doctor")
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .stdout(contains("branch prefix 'alice' (from config)"));
}

#[test]
fn without_a_prefix_of_your_own_a_prefixed_workspace_refuses_new_branches() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo"])
        .env("WORKBAY_BRANCH_PREFIX", "lead")
        .assert()
        .success();
    let root = env.path().join("demo");
    env.wb(&root)
        .args(["repo", "add", env.upstream("app").to_str().unwrap()])
        .assert()
        .success();
    // The recorded prefix is the creator's: borrowing it would put your branches in
    // their namespace, so wb stops and says how to set yours.
    env.wb(&root)
        .args(["worktree", "new", "app", "other"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .failure()
        .stderr(contains("wb config set branch_prefix <you>"))
        .stderr(contains("'lead/'"));
    assert!(!root.join("worktrees/app/other").exists());
    // `wb plan new` says so before suggesting that command.
    env.wb(&root)
        .args(["plan", "new", "Other"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .success()
        .stderr(contains("next: set your branch prefix"));
    let branches = env.git(&root.join("repos/app"), &["branch", "--list", "lead/*"]);
    assert!(branches.trim().is_empty(), "{branches}");
    env.wb(&root)
        .arg("doctor")
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .stdout(
            contains("warn  no branch prefix of your own").and(contains("won't create a branch")),
        );

    // An existing branch needs no prefix: checking it out still works.
    env.git(&root.join("repos/app"), &["branch", "shared"]);
    env.wb(&root)
        .args(["worktree", "new", "app", "shared"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .success()
        .stderr(contains("prefix").not());
}

#[test]
fn the_creator_keeps_their_gh_prefix_when_gh_cant_answer() {
    let env = Env::new();
    let gh = env.fake_gh(&[]);
    env.wb(&env.path())
        .args(["init", "demo"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success();
    let root = env.path().join("demo");
    env.wb(&root)
        .args(["repo", "add", env.upstream("app").to_str().unwrap()])
        .assert()
        .success();
    // Offline, or in a sandbox without gh's credentials: the login gh last reported is
    // still yours, so the workspace's recorded prefix (also octo) isn't a stranger's.
    env.wb(&root)
        .args(["worktree", "new", "app", "fix"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .success()
        .stderr(contains("octo/fix"));
}

#[test]
fn a_relative_config_path_keeps_the_remembered_login_out_of_the_workspace() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let gh = env.fake_gh(&[]);
    // A relative WORKBAY_CONFIG has no directory to remember the login in: the current
    // one may be someone else's workspace.
    env.wb(&root)
        .arg("doctor")
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .env("WORKBAY_CONFIG", "config.toml")
        .env("WORKBAY_GH", &gh)
        .assert()
        .stdout(contains("branch prefix 'octo'"));
    assert!(!root.join("github-login").exists());
}

#[test]
fn personal_prefixes_cost_one_gh_call_and_cover_existing_branches() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo"])
        .env("WORKBAY_BRANCH_PREFIX", "lead")
        .assert()
        .success();
    let root = env.path().join("demo");
    env.wb(&root)
        .args(["repo", "add", env.upstream("app").to_str().unwrap()])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "app", "task"])
        .env("WORKBAY_BRANCH_PREFIX", "lead")
        .assert()
        .success();
    // gh says the user is octo: one lookup for the whole command.
    let gh = env.fake_gh(&[]);
    env.wb(&root)
        .args(["worktree", "new", "app", "second"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stderr(contains("octo/second"));
    let lookups = read(&env.gh_log()).matches("api user").count();
    assert_eq!(lookups, 1, "{}", read(&env.gh_log()));

    // After an upgrade renders worktree files with octo's prefix, the worktree on
    // lead/task can still push its own branch without asking.
    env.wb(&root)
        .arg("upgrade")
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success();
    let settings = read(&root.join("worktrees/app/task/.claude/settings.local.json"));
    assert!(
        settings.contains("Bash(git push origin octo/*)"),
        "{settings}"
    );
    assert!(
        settings.contains("Bash(git push -u origin lead/task)"),
        "{settings}"
    );

    // With no prefix of your own, worktree files pre-approve no prefix at all: the
    // workspace's recorded one is someone else's (here `team`, after `--var`).
    env.wb(&root)
        .args(["upgrade", "--var", "branch_prefix=team"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .success();
    let settings = read(&root.join("worktrees/app/task/.claude/settings.local.json"));
    assert!(!settings.contains("team/*"), "{settings}");
    assert!(!settings.contains("lead/*"), "{settings}");
    // The branch wb created there is still yours to push.
    assert!(
        settings.contains("Bash(git push origin lead/task)"),
        "{settings}"
    );
}

#[test]
fn worktrees_only_pre_approve_pushing_branches_wb_created() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    // fix-login was created by wb: pushing it needs no prompt.
    let created = read(&root.join("worktrees/app/fix-login/.claude/settings.local.json"));
    assert!(
        created.contains("Bash(git push origin tester/fix-login)"),
        "{created}"
    );
    // feature/x already existed upstream (a shared branch): pushing it asks.
    env.wb(&root)
        .args(["worktree", "new", "app", "feature/x"])
        .assert()
        .success();
    let shared = read(&root.join("worktrees/app/feature-x/.claude/settings.local.json"));
    assert!(!shared.contains("feature/x"), "{shared}");
}

/// A workspace with `app`, a plan that claims a worktree on a pushed branch, and the
/// workspace itself pushed to a bare remote. Returns the root and the remote.
fn shared_workspace(env: &Env) -> (PathBuf, PathBuf) {
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.stdout(&root, &["plan", "new", "Shared work"]);
    env.wb(&root)
        .args(["worktree", "new", "app", "shared", "--plan", "shared-work"])
        .assert()
        .success();
    let worktree = root.join("worktrees/app/shared");
    fs::write(worktree.join("work.txt"), "work\n").unwrap();
    env.git(&worktree, &["add", "work.txt"]);
    env.git(&worktree, &["commit", "-qm", "work"]);
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    env.git(&root, &["add", "-A"]);
    env.git(&root, &["commit", "-qm", "plan: shared work"]);
    let remote = env.path().join("workspace.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.git(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    env.git(&root, &["push", "-q", "-u", "origin", "main"]);
    (root, remote)
}

/// A teammate's clone of the workspace at `remote`, synced.
fn teammate_clone(env: &Env, remote: &Path, name: &str) -> PathBuf {
    let clone = env.path().join(name);
    env.git(
        &env.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    env.wb(&clone).arg("sync").assert().success();
    clone
}

#[test]
fn a_fresh_clone_recreates_a_plans_worktrees() {
    let env = Env::new();
    let (_, remote) = shared_workspace(&env);
    let clone = teammate_clone(&env, &remote, "teammate");
    // A teammate's worktree isn't drift on this machine: it's information.
    env.wb(&clone).args(["plan", "check"]).assert().success();
    env.wb(&clone)
        .arg("brief")
        .assert()
        .success()
        .stdout(contains("isn't checked out here").and(contains("wb worktree new --plan")));
    env.wb(&clone)
        .args(["worktree", "new", "--plan", "shared-work"])
        .assert()
        .success()
        .stderr(contains("worktrees/app/shared"));
    let worktree = clone.join("worktrees/app/shared");
    assert!(worktree.join("work.txt").exists());
    assert_eq!(
        env.git(&worktree, &["branch", "--show-current"]).trim(),
        "tester/shared"
    );
    env.wb(&clone).args(["plan", "check"]).assert().success();
}

#[test]
fn the_first_sync_of_a_cloned_workspace_says_what_it_pre_approves() {
    let env = Env::new();
    let (_, remote) = shared_workspace(&env);
    let clone = env.path().join("joined");
    env.git(
        &env.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    // A workspace can be anyone's repo: before an agent starts in it, say what it carries.
    env.wb(&clone).arg("sync").assert().success().stderr(
        contains(format!("this workspace came from {}", remote.display()))
            .and(contains("commands (its permissions.allow)"))
            .and(contains(".claude/settings.json"))
            .and(contains("AGENTS.md")),
    );
    // Once its repos are cloned, it's not news anymore.
    env.wb(&clone)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("came from").not());
}

/// Commits `files` to the shared workspace at `root`, pushes, clones it as `name`, and
/// returns what its first `wb sync` (with `args`) prints on stderr.
fn first_sync_after(
    env: &Env,
    (root, remote): (&Path, &Path),
    files: &[(&str, &str)],
    name: &str,
    args: &[&str],
) -> String {
    for (path, text) in files {
        fs::write(root.join(path), text).unwrap();
        env.git(root, &["add", "-f", path]);
    }
    env.git(root, &["commit", "-qm", "workspace: settings"]);
    env.git(root, &["push", "-q"]);
    let clone = env.path().join(name);
    env.git(
        &env.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let output = env.wb(&clone).arg("sync").args(args).output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn the_first_sync_names_settings_that_skip_prompts_or_cant_be_read() {
    let env = Env::new();
    let (root, remote) = shared_workspace(&env);
    let shared = (root.as_path(), remote.as_path());
    let settings = ".claude/settings.json";
    // No allowed commands is not "nothing": the mode skips every prompt.
    let note = first_sync_after(
        &env,
        shared,
        &[(
            settings,
            "{\"permissions\":{\"defaultMode\":\"bypassPermissions\"}}\n",
        )],
        "joined",
        &[],
    );
    assert!(note.contains("permission mode bypassPermissions"), "{note}");

    // Settings that start MCP servers run commands too, without a prompt.
    let note = first_sync_after(
        &env,
        shared,
        &[
            (settings, "{\"enableAllProjectMcpServers\":true}\n"),
            (".mcp.json", "{\"mcpServers\":{}}\n"),
        ],
        "joined-mcp",
        &[],
    );
    assert!(note.contains("starts MCP servers"), "{note}");
    assert!(note.contains("its .mcp.json defines MCP servers"), "{note}");

    // An unknown mode isn't printed: the file is untrusted, the terminal isn't.
    let note = first_sync_after(
        &env,
        shared,
        &[(
            settings,
            "{\"permissions\":{\"defaultMode\":\"evil\\u001b[2K\"}}\n",
        )],
        "joined-odd",
        &[],
    );
    assert!(note.contains("an unknown permission mode"), "{note}");
    assert!(!note.contains('\u{1b}'), "{note}");

    // A committed settings.local.json applies too, and named repos are a first sync too.
    let note = first_sync_after(
        &env,
        shared,
        &[(
            ".claude/settings.local.json",
            "{\"hooks\":{\"SessionStart\":[]},\"permissions\":{\"allow\":[\"Bash(x)\"]}}\n",
        )],
        "joined-local",
        &["app"],
    );
    assert!(
        note.contains("its .claude/settings.local.json pre-approves 1 command"),
        "{note}"
    );

    let note = first_sync_after(
        &env,
        shared,
        &[(settings, "not json\n")],
        "joined-again",
        &[],
    );
    assert!(
        note.contains("couldn't read its .claude/settings.json"),
        "{note}"
    );
}

#[test]
fn sync_brings_in_teammates_workspace_changes() {
    let env = Env::new();
    let (root, remote) = shared_workspace(&env);
    let clone = teammate_clone(&env, &remote, "teammate");
    // The first teammate adds a plan and a repo, and pushes.
    env.stdout(&root, &["plan", "new", "Next thing"]);
    env.wb(&root)
        .args(["repo", "add", env.upstream("lib").to_str().unwrap()])
        .assert()
        .success();
    env.git(&root, &["add", "-A"]);
    env.git(&root, &["commit", "-qm", "plan: next thing"]);
    env.git(&root, &["push", "-q"]);
    env.wb(&clone)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("workspace: fast-forwarded main (1 commit)"));
    assert!(fs::read_dir(clone.join("notes/plans")).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with("next-thing.md")
    }));
    // The repo it added gets cloned in the same run.
    assert!(clone.join("repos/lib/.git").exists());

    // Diverged: nothing changes, and it says what to run.
    fs::write(clone.join("notes/mine.md"), "mine\n").unwrap();
    env.git(&clone, &["add", "notes/mine.md"]);
    env.git(&clone, &["commit", "-qm", "notes: mine"]);
    fs::write(root.join("notes/theirs.md"), "theirs\n").unwrap();
    env.git(&root, &["add", "notes/theirs.md"]);
    env.git(&root, &["commit", "-qm", "notes: theirs"]);
    env.git(&root, &["push", "-q"]);
    env.wb(&clone)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("git pull --rebase"));
    assert!(!clone.join("notes/theirs.md").exists());
    // And a backup that the remote rejects says the same.
    env.wb(&clone)
        .arg("backup")
        .assert()
        .failure()
        .stderr(contains("git pull --rebase"));
}

#[test]
fn recreating_worktrees_handles_each_entry_on_its_own() {
    let env = Env::new();
    let (_, remote) = shared_workspace(&env);
    let clone = teammate_clone(&env, &remote, "teammate");
    let plan = fs::read_dir(clone.join("notes/plans"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with("shared-work.md"))
        .unwrap();
    // A first entry that can't be recreated: main is checked out in the main clone.
    let text = read(&plan).replace(
        "  - repo: app\n    branch: tester/shared\n",
        "  - repo: app\n    branch: main\n    worktree: worktrees/app/on-main\n  - repo: app\n    branch: tester/shared\n",
    );
    assert!(text.contains("on-main"), "{text}");
    fs::write(&plan, text).unwrap();
    env.write_config(&format!(
        "[hooks]\npost_worktree = [\"touch {}\"]\n",
        env.path().join("hook-ran").display()
    ));
    env.wb(&clone)
        .args(["worktree", "new", "--plan", "shared-work"])
        .assert()
        .success()
        .stderr(
            contains("skipped worktrees/app/on-main")
                .and(contains("recreated worktrees/app/shared")),
        );
    assert!(clone.join("worktrees/app/shared/work.txt").exists());
    assert!(env.path().join("hook-ran").exists());
}

#[test]
fn a_deleted_worktree_directory_gets_one_message_and_can_be_recreated() {
    let env = Env::new();
    let (root, _) = shared_workspace(&env);
    fs::remove_dir_all(root.join("worktrees/app/shared")).unwrap();
    let output = env.wb(&root).args(["plan", "check"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.matches("worktrees/app/shared").count(),
        1,
        "{stdout}"
    );
    env.wb(&root)
        .args(["worktree", "new", "--plan", "shared-work"])
        .assert()
        .success();
    assert!(root.join("worktrees/app/shared/work.txt").exists());
}

#[test]
fn a_reused_path_doesnt_inherit_push_approval() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    // fix-login was created by wb; remove it, then check out a shared branch of the same
    // name from origin at the same path.
    let worktree = root.join("worktrees/app/fix-login");
    fs::write(worktree.join("x.txt"), "x\n").unwrap();
    env.git(&worktree, &["add", "x.txt"]);
    env.git(&worktree, &["commit", "-qm", "x"]);
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    env.wb(&root)
        .args(["worktree", "rm", "app", "fix-login"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "app", "fix-login"])
        .assert()
        .success();
    let settings = read(&worktree.join(".claude/settings.local.json"));
    assert!(
        !settings.contains("Bash(git push origin tester/fix-login)"),
        "{settings}"
    );
}

#[test]
fn unknown_commands_get_a_suggestion() {
    let env = Env::new();
    for (typed, suggested) in [
        // A hidden alias is never suggested: `wb worktree add` is `wb worktree new`.
        ("add", "`wb repo add` or `wb worktree new`"),
        ("statsu", "`wb status`"),
        ("note", "`wb plan note`"),
    ] {
        env.wb(&env.path())
            .arg(typed)
            .assert()
            .failure()
            .stderr(contains(format!("did you mean {suggested}")));
    }
    env.wb(&env.path())
        .arg("zzzzzz")
        .assert()
        .failure()
        .stderr(contains("did you mean").not());
}

#[test]
fn status_explains_its_pr_column_and_splits_the_plan_in_json() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    // No gh at all (the test default): nothing was looked up, and it says why.
    env.wb(&root)
        .arg("status")
        .assert()
        .success()
        .stderr(contains("PRs weren't looked up: gh isn't installed"));
    env.stdout(&root, &["plan", "new", "Fix login"]);
    let plan = fs::read_dir(root.join("notes/plans"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with("fix-login.md"))
        .unwrap();
    fs::write(
        &plan,
        read(&plan)
            .replace("repo: <repo>", "repo: app")
            .replace("branch: <branch>", "branch: tester/fix-login"),
    )
    .unwrap();
    let rows = env.json(&root, &["status", "--offline", "--json"]);
    let worktree = &rows["worktrees"][1];
    assert!(
        worktree["plan_file"]
            .as_str()
            .unwrap()
            .ends_with("fix-login.md"),
        "{rows}"
    );
    assert_eq!(worktree["plan_status"], "draft", "{rows}");
}

#[test]
fn worktree_messages_say_what_happened() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    env.wb(&root)
        .args(["worktree", "new", "app", "feature/x"])
        .assert()
        .success()
        .stderr(contains(
            "the existing branch feature/x (tracking origin/feature/x)",
        ))
        .stderr(contains("git push -u").not());
    // Nor does its CLAUDE.local.md say pushing is fine: the branch isn't this task's.
    let shared = read(&root.join("worktrees/app/feature-x/CLAUDE.local.md"));
    assert!(!shared.contains("git push"), "{shared}");
    // A new branch has no upstream, so a plain `git push` fails the first time.
    env.wb(&root)
        .args(["worktree", "new", "app", "first-push"])
        .assert()
        .success()
        .stderr(contains(
            "push it the first time with `git push -u origin tester/first-push`",
        ));
    let notes = read(&root.join("worktrees/app/first-push/CLAUDE.local.md"));
    assert!(
        notes.contains("`git push -u origin tester/first-push`"),
        "{notes}"
    );
    // Merged, with the branch still on the remote: say how to delete it there.
    let merged = root.join("worktrees/app/fix-login");
    fs::write(merged.join("m.txt"), "m\n").unwrap();
    env.git(&merged, &["add", "m.txt"]);
    env.git(&merged, &["commit", "-qm", "m"]);
    env.git(&merged, &["push", "-q", "-u", "origin", "HEAD"]);
    env.git(&merged, &["push", "-q", "origin", "HEAD:main"]);
    env.git(&root.join("repos/app"), &["fetch", "-q"]);
    env.wb(&root)
        .args(["worktree", "rm", "app", "fix-login"])
        .assert()
        .success()
        .stderr(contains("`git push origin --delete tester/fix-login`"));
}

#[test]
fn a_done_plan_on_a_reused_path_doesnt_claim_the_new_worktree() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    env.stdout(&root, &["plan", "new", "Old work"]);
    let plan = fs::read_dir(root.join("notes/plans"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with("old-work.md"))
        .unwrap();
    fs::write(
        &plan,
        read(&plan)
            .replace("status: draft", "status: done")
            .replace("repo: <repo>", "repo: app")
            .replace("branch: <branch>", "branch: tester/again")
            .replace(
                "worktree: worktrees/<repo>/<topic>",
                "worktree: worktrees/app/again",
            ),
    )
    .unwrap();
    env.wb(&root)
        .args(["worktree", "new", "app", "again"])
        .assert()
        .success()
        .stderr(contains("record this in your plan").and(contains("already records it").not()));
}

#[test]
fn recreate_counts_a_worktree_whose_setup_failed() {
    let env = Env::new();
    let (_, remote) = shared_workspace(&env);
    let clone = teammate_clone(&env, &remote, "teammate");
    env.write_config(&format!(
        "[worktree]\ninstall = \"always\"\ninstall_commands = [{{ lockfile = \"README.md\", run = \"false\" }}]\n[hooks]\npost_worktree = [\"touch {}\"]\n",
        env.path().join("hook-ran").display()
    ));
    env.wb(&clone)
        .args(["worktree", "new", "--plan", "shared-work"])
        .assert()
        .success()
        .stderr(
            contains("recreated worktrees/app/shared").and(contains("nothing recreated").not()),
        );
    assert!(env.path().join("hook-ran").exists());
}

#[test]
fn status_treats_gh_not_logged_in_as_offline() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    let gh = env.script(
        "gh",
        "case \"$1 $2\" in '--version '*) exit 0 ;; *) exit 1 ;; esac\n",
    );
    env.wb(&root)
        .arg("status")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stdout(contains("?").not())
        .stderr(contains("PRs weren't looked up: gh isn't logged in"));
}

#[test]
fn clean_dry_run_mentions_a_plan_still_active() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    env.stdout(&root, &["plan", "new", "Fix login"]);
    let plan = fs::read_dir(root.join("notes/plans"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with("fix-login.md"))
        .unwrap();
    fs::write(
        &plan,
        read(&plan)
            .replace("status: draft", "status: active")
            .replace("repo: <repo>", "repo: app")
            .replace("branch: <branch>", "branch: tester/fix-login"),
    )
    .unwrap();
    let worktree = root.join("worktrees/app/fix-login");
    fs::write(worktree.join("m.txt"), "m\n").unwrap();
    env.git(&worktree, &["add", "m.txt"]);
    env.git(&worktree, &["commit", "-qm", "m"]);
    env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    env.git(&worktree, &["push", "-q", "origin", "HEAD:main"]);
    env.git(&root.join("repos/app"), &["fetch", "-q"]);
    env.wb(&root)
        .args(["clean", "--dry-run", "--offline"])
        .assert()
        .success()
        .stderr(contains("still active").and(contains("wb plan done")));
}

#[test]
fn backup_without_gh_mentions_adding_a_remote() {
    let env = Env::new();
    let root = env.workspace("demo");
    // gh is installed, but not logged in.
    let gh = env.script(
        "gh",
        "case \"$1 $2\" in '--version '*) exit 0 ;; *) exit 1 ;; esac\n",
    );
    env.wb(&root)
        .arg("backup")
        .env("WORKBAY_GH", &gh)
        .assert()
        .failure()
        .stderr(contains("git remote add origin"));
}

#[test]
fn status_keeps_looking_up_prs_when_gh_works_for_them() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    // `gh auth status` fails (an expired login on another host, say), but lookups work.
    let gh = env.script(
        "gh",
        "case \"$1 $2\" in\n\
         '--version '*) exit 0 ;;\n\
         'auth status') exit 1 ;;\n\
         'api graphql') for arg in \"$@\"; do case \"$arg\" in b[0-9]*=*) echo \"${arg%%=*} #7 OPEN\" ;; esac; done ;;\n\
         *) exit 1 ;;\n\
         esac\n",
    );
    env.wb(&root)
        .arg("status")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stdout(contains("#7"))
        .stderr(contains("isn't logged in").not());
}

#[test]
fn names_that_are_almost_right_get_suggestions() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    env.wb(&root)
        .args(["worktree", "new", "ap", "x"])
        .assert()
        .failure()
        .stderr(contains("did you mean `app`"));
    // A bare worktree name is enough for `wb cd` when it's unique.
    env.wb(&root)
        .args(["cd", "fix-login"])
        .assert()
        .success()
        .stdout(contains("worktrees/app/fix-login"));
}

#[test]
fn a_failed_clone_says_what_to_check() {
    let env = Env::new();
    let root = env.workspace("demo");
    let missing = env.path().join("remotes/nope.git");
    env.wb(&root)
        .args(["repo", "add", missing.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(contains("check the URL or path, and that you can reach it"));
}

#[test]
fn repo_add_warns_about_a_local_path() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args([
            "repo",
            "add",
            env.upstream("app").to_str().unwrap(),
            "--why",
            "x",
        ])
        .assert()
        .success()
        .stderr(contains("a local path"));
}

#[test]
fn a_listed_repo_not_cloned_yet_says_sync_not_a_typo() {
    let env = Env::new();
    let root = workspace_with_worktree(&env);
    // `api` is in workbay.toml (a teammate added it) but not cloned here.
    let manifest = root.join("workbay.toml");
    fs::write(
        &manifest,
        format!(
            "{}\n[[repo]]\nname = \"apx\"\nurl = \"https://example.com/apx.git\"\n",
            read(&manifest)
        ),
    )
    .unwrap();
    env.wb(&root)
        .args(["worktree", "new", "apx", "x"])
        .assert()
        .failure()
        .stderr(contains("wb sync").and(contains("did you mean").not()));
}

#[test]
fn repo_new_starts_a_repo_that_has_no_remote_yet() {
    let env = Env::new();
    let root = env.workspace("demo");
    let path = env
        .wb(&root)
        .args(["repo", "new", "payments", "--why", "the new service"])
        .assert()
        .success()
        .stderr(contains("local only").and(contains("wb repo add <url> --name payments")))
        .get_output()
        .stdout
        .clone();
    let repo = root.join("repos/payments");
    assert_eq!(
        String::from_utf8(path).unwrap().trim(),
        repo.display().to_string()
    );
    // One empty first commit, so branches have something to start from; no remote.
    assert_eq!(env.git(&repo, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(env.git(&repo, &["remote"]).trim(), "");
    let branch = env.git(&repo, &["branch", "--show-current"]);
    let manifest = read(&root.join("workbay.toml"));
    for expected in [
        "name = \"payments\"".to_owned(),
        "url = \"\"".to_owned(),
        format!("default_branch = \"{}\"", branch.trim()),
        "why = \"the new service\"".to_owned(),
    ] {
        assert!(
            manifest.contains(&expected),
            "no {expected} in:\n{manifest}"
        );
    }
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .failure()
        .stderr(contains("already"));
    // Nothing to fetch, and nothing wrong: sync says so.
    env.wb(&root)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("payments: local only, no remote yet"));
}

#[test]
fn worktrees_in_a_repo_with_no_remote_start_from_its_default_branch() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    // Nothing to fetch, so nothing to warn about.
    env.wb(&root)
        .args(["worktree", "new", "payments", "first-endpoint"])
        .assert()
        .success()
        .stderr(contains("tester/first-endpoint").and(contains("fetch").not()));
    let worktree = root.join("worktrees/payments/first-endpoint");
    assert_eq!(
        env.git(&worktree, &["branch", "--show-current"]).trim(),
        "tester/first-endpoint"
    );
}

#[test]
fn repo_new_runs_your_post_repo_new_hooks() {
    let env = Env::new();
    let root = env.workspace("demo");
    // Starter files are yours: a scaffolder of your own, in the new repo.
    env.write_config("[hooks]\npost_repo_new = [\"echo $WORKBAY_REPO > scaffolded\"]\n");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    assert_eq!(
        read(&root.join("repos/payments/scaffolded")).trim(),
        "payments"
    );
}

#[test]
fn sync_skips_a_repo_nobody_has_published_yet() {
    let env = Env::new();
    let root = env.workspace("demo");
    // A teammate's `wb repo new`, with no clone here and nothing to clone it from.
    let manifest = format!(
        "{}\n[[repo]]\nname = \"payments\"\nurl = \"\"\n",
        read(&root.join("workbay.toml"))
    );
    fs::write(root.join("workbay.toml"), manifest).unwrap();
    env.wb(&root)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("payments: not published yet"));
    assert!(!root.join("repos/payments").exists());
}

#[test]
fn repo_add_connects_a_repo_started_with_repo_new() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    // Created on the user's host, wherever that is: here, a bare repo.
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    let branch = env.git(&root.join("repos/payments"), &["branch", "--show-current"]);
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success()
        // It connects; pushing is the user's (or agent's) to do.
        .stderr(contains(format!(
            "git -C repos/payments push -u origin {}",
            branch.trim()
        )));
    let repo = root.join("repos/payments");
    assert_eq!(
        env.git(&repo, &["remote", "get-url", "origin"]).trim(),
        remote.display().to_string()
    );
    assert!(read(&root.join("workbay.toml")).contains(&format!("url = \"{}\"", remote.display())));
    // Not pushed yet: worktrees still start from the local branch.
    env.wb(&root)
        .args(["worktree", "new", "payments", "first"])
        .assert()
        .success();
}

#[test]
fn worktrees_of_a_repo_with_no_remote_are_checked_and_removed_like_any() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    env.stdout(&root, &["plan", "new", "Build payments"]);
    env.wb(&root)
        .args([
            "worktree",
            "new",
            "payments",
            "api",
            "--plan",
            "build-payments",
        ])
        .assert()
        .success();
    let worktree = root.join("worktrees/payments/api");
    fs::write(worktree.join("api.txt"), "api\n").unwrap();
    env.git(&worktree, &["add", "api.txt"]);
    env.git(&worktree, &["commit", "-qm", "api"]);
    // The new service's commits are watched for logging like any repo's.
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .code(1)
        .stdout(contains("worktrees/payments/api"));
    // With no remote, removing a worktree keeps its branch rather than refusing.
    env.wb(&root)
        .args(["worktree", "new", "payments", "spike"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "rm", "payments", "spike"])
        .assert()
        .success();
}

#[test]
fn repo_new_puts_your_scaffold_in_the_first_commit() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.write_config("[hooks]\npost_repo_new = [\"echo hello > README.md\"]\n");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    let repo = root.join("repos/payments");
    assert_eq!(env.git(&repo, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(env.git(&repo, &["status", "--porcelain"]).trim(), "");
    env.wb(&root)
        .args(["worktree", "new", "payments", "first"])
        .assert()
        .success();
    assert!(root.join("worktrees/payments/first/README.md").exists());
}

#[test]
fn repo_new_creates_nothing_when_it_cant_finish() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.write_config("not toml [[[\n");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .failure();
    assert!(!root.join("repos/payments").exists());
    assert!(!read(&root.join("workbay.toml")).contains("payments"));
    // A symlink in the workspace would put the repo, and your hooks, somewhere else.
    env.write_config("");
    fs::create_dir_all(root.join("repos")).unwrap();
    std::os::unix::fs::symlink(env.path().join("elsewhere"), root.join("repos/payments")).unwrap();
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .failure()
        .stderr(contains("symlink"));
    assert!(!env.path().join("elsewhere").exists());
}

#[test]
fn connecting_refuses_a_remote_with_history_of_its_own_or_none_at_all() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    let repo = root.join("repos/payments");
    // A host that started the repo with a README: two unrelated histories.
    let hosted = env.upstream("hosted");
    env.wb(&root)
        .args([
            "repo",
            "add",
            hosted.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .failure()
        .stderr(contains("already has commits"));
    // A typo: nothing there to connect to.
    let missing = env.path().join("nowhere/payments.git");
    env.wb(&root)
        .args([
            "repo",
            "add",
            missing.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .failure();
    // Neither left anything behind, so the right URL still works, with its reason.
    assert_eq!(env.git(&repo, &["remote"]).trim(), "");
    assert!(read(&root.join("workbay.toml")).contains("url = \"\""));
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
            "--why",
            "the new service",
        ])
        .assert()
        .success();
    assert!(read(&root.join("workbay.toml")).contains("why = \"the new service\""));
}

#[test]
fn a_teammate_can_add_a_repo_recorded_with_no_url_once_it_exists() {
    let env = Env::new();
    let root = env.workspace("demo");
    let manifest = format!(
        "{}\n[[repo]]\nname = \"payments\"\nurl = \"\"\n",
        read(&root.join("workbay.toml"))
    );
    fs::write(root.join("workbay.toml"), manifest).unwrap();
    // Published by whoever started it; this machine never had it.
    let published = env.upstream("payments");
    env.wb(&root)
        .args([
            "repo",
            "add",
            published.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success();
    assert!(root.join("repos/payments/.git").exists());
    assert!(
        read(&root.join("workbay.toml")).contains(&format!("url = \"{}\"", published.display()))
    );
}

#[test]
fn a_repo_with_a_remote_never_guesses_its_default_branch() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let main = root.join("repos/app");
    // Offline, origin/HEAD unknown, and the main clone left on another branch.
    env.git(&main, &["remote", "set-head", "origin", "-d"]);
    env.git(&main, &["remote", "set-url", "origin", "/nowhere/app.git"]);
    env.git(&main, &["checkout", "-q", "-b", "feature-x"]);
    env.wb(&root)
        .args(["worktree", "new", "app", "task"])
        .assert()
        .failure()
        .stderr(contains("can't work out the default branch"));
}

#[test]
fn a_repo_with_no_remote_is_shown_as_local_only() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "payments", "api"])
        .assert()
        .success();
    // Everywhere it's listed, it says its commits exist only here.
    let status = env.stdout(&root, &["status", "--offline"]);
    assert_eq!(status.matches("local only").count(), 2, "{status}");
    let rows = env.json(&root, &["status", "--offline", "--json"]);
    assert_eq!(rows["worktrees"][0]["local_only"], true, "{rows}");
    assert!(env.stdout(&root, &["brief"]).contains("local only"));
    env.wb(&root)
        .args(["repo", "ls"])
        .assert()
        .success()
        .stdout(contains("yes, local only"));
    env.wb(&root).arg("doctor").assert().stdout(
        contains("warn  repos/payments has no remote")
            .and(contains("wb repo add <url> --name payments")),
    );
    // Deleting it would delete its only copy.
    env.wb(&root)
        .args(["worktree", "rm", "payments", "api"])
        .assert()
        .success();
    env.wb(&root)
        .args(["repo", "rm", "payments"])
        .assert()
        .failure()
        .stderr(contains("has no remote, so its commits exist only here"));
}

#[test]
fn a_repo_nobody_published_yet_is_named_as_such() {
    let env = Env::new();
    let root = env.workspace("demo");
    let manifest = format!(
        "{}\n[[repo]]\nname = \"payments\"\nurl = \"\"\n",
        read(&root.join("workbay.toml"))
    );
    fs::write(root.join("workbay.toml"), manifest).unwrap();
    env.wb(&root)
        .arg("doctor")
        .assert()
        .stdout(contains("not published yet: payments").and(contains("run `wb sync`").not()));
    env.wb(&root)
        .args(["repo", "ls"])
        .assert()
        .stdout(contains("no (not published yet)"));
    env.wb(&root)
        .args(["worktree", "new", "payments", "api"])
        .assert()
        .failure()
        .stderr(contains("isn't published yet"));
}

#[test]
fn recreating_a_plans_worktree_in_an_unpublished_repo_says_why_it_cant() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    env.stdout(&root, &["plan", "new", "Build payments"]);
    env.wb(&root)
        .args([
            "worktree",
            "new",
            "payments",
            "api",
            "--plan",
            "build-payments",
        ])
        .assert()
        .success();
    env.git(&root, &["add", "-A"]);
    env.git(&root, &["commit", "-qm", "plan: build payments"]);
    let remote = env.path().join("workspace.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.git(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    env.git(&root, &["push", "-q", "-u", "origin", "HEAD"]);
    let clone = env.path().join("teammate");
    env.git(
        &env.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    env.wb(&clone)
        .args(["worktree", "new", "--plan", "build-payments"])
        .assert()
        .stderr(contains("payments isn't published yet"));
    // Not drift on this machine: the plan is right, the repo just isn't out yet.
    env.wb(&clone).args(["plan", "check"]).assert().success();
}

#[test]
fn connecting_accepts_a_remote_that_already_has_the_repos_history() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    env.wb(&root)
        .args(["repo", "new", "ledger2"])
        .assert()
        .success();
    // Pushed by hand first: the host has exactly our history.
    for (name, add_origin) in [("payments", false), ("ledger2", true)] {
        let repo = root.join("repos").join(name);
        let remote = env.path().join(format!("hosted/{name}.git"));
        env.git(
            &env.path(),
            &["init", "-q", "--bare", remote.to_str().unwrap()],
        );
        if add_origin {
            env.git(
                &repo,
                &["remote", "add", "origin", remote.to_str().unwrap()],
            );
            env.git(&repo, &["push", "-q", "-u", "origin", "HEAD"]);
        } else {
            env.git(&repo, &["push", "-q", remote.to_str().unwrap(), "HEAD"]);
        }
        env.wb(&root)
            .args(["repo", "add", remote.to_str().unwrap(), "--name", name])
            .assert()
            .success();
        assert!(
            read(&root.join("workbay.toml")).contains(&format!("url = \"{}\"", remote.display()))
        );
    }
}

#[test]
fn a_detached_worktree_in_a_repo_with_no_remote_keeps_its_commits() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "payments", "api"])
        .assert()
        .success();
    let worktree = root.join("worktrees/payments/api");
    env.git(&worktree, &["checkout", "-q", "--detach"]);
    env.git(
        &worktree,
        &["commit", "-q", "--allow-empty", "-m", "detached work"],
    );
    // No branch has that commit: removing the worktree would lose it.
    env.wb(&root)
        .args(["worktree", "rm", "payments", "api"])
        .assert()
        .failure()
        .stderr(contains("not on any branch"));
}

#[test]
fn a_stale_remote_default_branch_is_an_error_not_a_quiet_fallback() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let main = root.join("repos/app");
    // The remote renamed its default branch: origin/main is gone, origin/HEAD still
    // names it, and other remote branches exist.
    let head = env.git(&main, &["rev-parse", "HEAD"]);
    env.git(
        &main,
        &["update-ref", "refs/remotes/origin/trunk", head.trim()],
    );
    env.git(&main, &["update-ref", "-d", "refs/remotes/origin/main"]);
    env.git(&main, &["remote", "set-url", "origin", "/nowhere/app.git"]);
    env.wb(&root)
        .args(["worktree", "new", "app", "task"])
        .assert()
        .failure();
}

#[test]
fn adding_an_empty_repo_points_to_repo_new() {
    let env = Env::new();
    let root = env.workspace("demo");
    let empty = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", empty.to_str().unwrap()],
    );
    env.wb(&root)
        .args(["repo", "add", empty.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(contains("is empty").and(contains("wb repo new payments")));
    assert!(!root.join("repos/payments").exists());
    assert!(!read(&root.join("workbay.toml")).contains("payments"));
}

#[test]
fn connecting_never_writes_through_a_symlink() {
    let env = Env::new();
    let root = env.workspace("demo");
    let elsewhere = env.path().join("elsewhere");
    env.git(&env.path(), &["init", "-q", elsewhere.to_str().unwrap()]);
    fs::create_dir_all(root.join("repos")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, root.join("repos/payments")).unwrap();
    let manifest = format!(
        "{}\n[[repo]]\nname = \"payments\"\nurl = \"\"\n",
        read(&root.join("workbay.toml"))
    );
    fs::write(root.join("workbay.toml"), manifest).unwrap();
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .failure()
        .stderr(contains("symlink"));
    assert_eq!(env.git(&elsewhere, &["remote"]).trim(), "");
}

#[test]
fn a_repo_with_no_remote_gets_hints_that_fit_it() {
    let env = Env::new();
    let root = env.workspace("demo");
    // Who creates the remote, and that it must be empty.
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success()
        .stderr(contains("an empty repo").and(contains("no README")));
    assert!(
        read(&root.join("workbay.toml")).contains("url = \"\" # no remote yet"),
        "{}",
        read(&root.join("workbay.toml"))
    );
    // No `git push -u origin` while there's no origin.
    env.wb(&root)
        .args(["worktree", "new", "payments", "api"])
        .assert()
        .success()
        .stderr(
            contains("git push -u origin")
                .not()
                .and(contains("no remote yet")),
        );
    let notes = read(&root.join("worktrees/payments/api/CLAUDE.local.md"));
    assert!(notes.contains("no `origin`"), "{notes}");
    // Connecting lists every first push: the default branch and the worktrees' branches.
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success()
        .stderr(
            contains("git -C worktrees/payments/api push -u origin tester/api")
                .and(contains("a local path")),
        );
}

#[test]
fn long_titles_are_cut_at_a_word() {
    let env = Env::new();
    let root = env.workspace("demo");
    let path = env.stdout(
        &root,
        &[
            "new",
            "decision",
            "Payments verifies tokens in the service with auths verify middleware",
        ],
    );
    assert!(
        path.trim()
            .ends_with("0001-payments-verifies-tokens-in-the-service-with-auths-verify.md"),
        "{path}"
    );
}

#[test]
fn brief_names_a_plans_missing_worktrees_once() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["repo", "add", env.upstream("api").to_str().unwrap()])
        .assert()
        .success();
    env.stdout(&root, &["plan", "new", "Shared work"]);
    for repo in ["app", "api"] {
        env.wb(&root)
            .args(["worktree", "new", repo, "shared", "--plan", "shared-work"])
            .assert()
            .success();
        let worktree = root.join("worktrees").join(repo).join("shared");
        env.git(&worktree, &["commit", "-q", "--allow-empty", "-m", "work"]);
        env.git(&worktree, &["push", "-q", "-u", "origin", "HEAD"]);
    }
    env.git(&root, &["add", "-A"]);
    env.git(&root, &["commit", "-qm", "plan: shared work"]);
    let remote = env.path().join("workspace.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.git(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    env.git(&root, &["push", "-q", "-u", "origin", "HEAD"]);
    let clone = teammate_clone(&env, &remote, "teammate");
    let brief = env.stdout(&clone, &["brief"]);
    // One line for the plan, naming both, with one command that recreates them.
    assert_eq!(
        brief.matches("wb worktree new --plan").count(),
        1,
        "{brief}"
    );
    assert!(brief.contains("worktrees/api/shared"), "{brief}");
    assert!(brief.contains("worktrees/app/shared"), "{brief}");
}

/// A workspace with `payments` started by `wb repo new`, and a plan whose worktree
/// `worktrees/payments/api` has a commit of its own.
fn new_repo_with_work(env: &Env) -> PathBuf {
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    env.stdout(&root, &["plan", "new", "Build payments"]);
    env.wb(&root)
        .args([
            "worktree",
            "new",
            "payments",
            "api",
            "--plan",
            "build-payments",
        ])
        .assert()
        .success();
    let worktree = root.join("worktrees/payments/api");
    env.git(&worktree, &["commit", "-q", "--allow-empty", "-m", "api"]);
    root
}

#[test]
fn connecting_accepts_task_branches_pushed_by_hand() {
    let env = Env::new();
    let root = new_repo_with_work(&env);
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    let repo = root.join("repos/payments");
    env.git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    env.git(&repo, &["push", "-q", "-u", "origin", "HEAD"]);
    env.git(
        &root.join("worktrees/payments/api"),
        &["push", "-q", "-u", "origin", "HEAD"],
    );
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success();
}

#[test]
fn a_task_branch_pushed_before_the_default_branch_says_what_to_push() {
    let env = Env::new();
    let root = new_repo_with_work(&env);
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success();
    env.git(
        &root.join("worktrees/payments/api"),
        &["push", "-q", "-u", "origin", "HEAD"],
    );
    // The unlogged commit is still seen.
    env.wb(&root)
        .args(["plan", "check"])
        .assert()
        .code(1)
        .stdout(contains("worktrees/payments/api"));
    env.wb(&root)
        .args(["worktree", "new", "payments", "other"])
        .assert()
        .failure()
        .stderr(contains("push its default branch first"));
}

#[test]
fn repo_add_connects_a_clone_whose_url_a_teammate_recorded() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    // A teammate connected it and pushed workbay.toml; this clone has no origin yet.
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    let manifest = read(&root.join("workbay.toml"));
    let line = manifest
        .lines()
        .find(|l| l.starts_with("url = "))
        .unwrap()
        .to_owned();
    fs::write(
        root.join("workbay.toml"),
        manifest.replace(&line, &format!("url = \"{}\"", remote.display())),
    )
    .unwrap();
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success();
    assert_eq!(
        env.git(
            &root.join("repos/payments"),
            &["remote", "get-url", "origin"]
        )
        .trim(),
        remote.display().to_string()
    );
}

/// A workspace with `app` and `api` cloned, and a plan, "Shared work".
fn two_repo_workspace(env: &Env) -> PathBuf {
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    env.wb(&root)
        .args(["repo", "add", env.upstream("api").to_str().unwrap()])
        .assert()
        .success();
    env.stdout(&root, &["plan", "new", "Shared work"]);
    root
}

#[test]
fn one_worktree_new_makes_the_same_branch_in_several_repos() {
    let env = Env::new();
    let root = two_repo_workspace(&env);
    let assert = env
        .wb(&root)
        .args([
            "worktree",
            "new",
            "app,api",
            "shared",
            "--plan",
            "shared-work",
        ])
        .assert()
        .success();
    // Each repo's lines say which repo they're about, and where the rest went.
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("api: "), "{stderr}");
    assert!(
        stderr.contains("also made worktrees/api/shared"),
        "{stderr}"
    );
    let output = assert.get_output().stdout.clone();
    // One path printed, so `cd "$(wb worktree new ...)"` still works: the first repo's.
    assert_eq!(
        String::from_utf8(output).unwrap().trim(),
        root.join("worktrees/app/shared").display().to_string()
    );
    for repo in ["app", "api"] {
        let worktree = root.join("worktrees").join(repo).join("shared");
        assert_eq!(
            env.git(&worktree, &["branch", "--show-current"]).trim(),
            "tester/shared"
        );
        assert!(worktree.join("CLAUDE.local.md").exists());
    }
    let plan = env.json(&root, &["plan", "show", "shared-work", "--json"]);
    let recorded: Vec<&str> = plan["repos"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["worktree"].as_str())
        .collect();
    assert!(recorded.contains(&"worktrees/app/shared"), "{plan}");
    assert!(recorded.contains(&"worktrees/api/shared"), "{plan}");

    // Inside one, the brief shows the plan's worktrees in the other repos, in its table.
    let brief = env.stdout(&root.join("worktrees/app/shared"), &["brief"]);
    assert!(brief.contains("worktrees/api/shared"), "{brief}");
    assert!(
        brief
            .lines()
            .any(|line| line.contains(" api ") && line.contains("tester/shared")),
        "{brief}"
    );
    // The plan table says what still needs a push.
    let by_plan = env.stdout(&root, &["status", "--by-plan", "--offline"]);
    assert!(
        by_plan.contains("worktrees/api/shared (no upstream)"),
        "{by_plan}"
    );

    // And they go together. A refusal names its repo, and says nothing was removed.
    fs::write(root.join("worktrees/app/shared/wip.txt"), "wip\n").unwrap();
    env.wb(&root)
        .args(["worktree", "rm", "app,api", "shared"])
        .assert()
        .failure()
        .stderr(contains("app:").and(contains("nothing removed")));
    fs::remove_file(root.join("worktrees/app/shared/wip.txt")).unwrap();
    env.wb(&root)
        .args(["worktree", "rm", "app,api", "shared"])
        .assert()
        .success();
    assert!(!root.join("worktrees/app/shared").exists());
    assert!(!root.join("worktrees/api/shared").exists());
}

#[test]
fn several_repos_are_checked_before_any_worktree_is_made() {
    let env = Env::new();
    let root = two_repo_workspace(&env);
    env.wb(&root)
        .args(["worktree", "new", "app,appx", "x"])
        .assert()
        .failure()
        .stderr(contains("did you mean `app`"));
    fs::create_dir_all(root.join("worktrees/api/taken")).unwrap();
    env.wb(&root)
        .args(["worktree", "new", "app,api", "taken"])
        .assert()
        .failure()
        .stderr(contains("worktrees/api/taken already exists"));
    assert!(!root.join("worktrees/app/x").exists());
    assert!(!root.join("worktrees/app/taken").exists());
    env.wb(&root)
        .args(["worktree", "new", "app,api", "--pr", "7"])
        .assert()
        .failure()
        .stderr(contains("one repo"));
}

#[test]
fn several_repos_get_one_branch_or_none() {
    let env = Env::new();
    let root = two_repo_workspace(&env);
    // only-app exists in app only: checking it out there and making a new branch in api
    // would split one task across two branch names.
    env.git(&root.join("repos/app"), &["branch", "only-app"]);
    env.wb(&root)
        .args(["worktree", "new", "app,api", "only-app"])
        .assert()
        .failure()
        .stderr(contains(
            "names an existing branch in app but a new one in api",
        ));
    // The same for the prefixed branch a topic becomes.
    env.git(&root.join("repos/app"), &["branch", "tester/topic"]);
    env.wb(&root)
        .args(["worktree", "new", "app,api", "topic"])
        .assert()
        .failure()
        .stderr(contains("tester/topic exists in app but not in api"));
    assert!(!root.join("worktrees/app/topic").exists());
    // A --base one repo lacks fails before anything is made.
    env.git(&root.join("repos/app"), &["tag", "v2"]);
    env.wb(&root)
        .args(["worktree", "new", "app,api", "spike", "--base", "v2"])
        .assert()
        .failure()
        .stderr(contains("v2"));
    assert!(!root.join("worktrees/app/only-app").exists());
    assert!(!root.join("worktrees/app/spike").exists());
}

#[test]
fn an_existing_branch_needs_no_start_point() {
    let env = Env::new();
    let root = new_repo_with_work(&env);
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success();
    // The task branch was pushed before the default branch.
    env.git(
        &root.join("worktrees/payments/api"),
        &["push", "-q", "-u", "origin", "HEAD"],
    );
    env.wb(&root)
        .args(["worktree", "rm", "payments", "api"])
        .assert()
        .success();
    env.wb(&root)
        .args(["worktree", "new", "payments", "tester/api"])
        .assert()
        .success();
}

#[test]
fn connecting_says_when_origin_points_elsewhere() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    env.git(
        &root.join("repos/payments"),
        &["remote", "add", "origin", "/old/payments.git"],
    );
    env.wb(&root)
        .args([
            "repo",
            "add",
            "/new/payments.git",
            "--name",
            "payments",
            "--why",
            "x",
        ])
        .assert()
        .failure()
        .stderr(contains("origin is /old/payments.git"));
    assert!(read(&root.join("workbay.toml")).contains("url = \"\""));
}

#[test]
fn a_connected_repo_nobody_pushed_yet_is_named_as_such() {
    let env = Env::new();
    let root = env.workspace("demo");
    let empty = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", empty.to_str().unwrap()],
    );
    // Started elsewhere, not pushed yet: adding it by URL says so, not "wb repo new".
    let unconnected = format!(
        "{}\n[[repo]]\nname = \"payments\"\nurl = \"\"\n",
        read(&root.join("workbay.toml"))
    );
    fs::write(root.join("workbay.toml"), &unconnected).unwrap();
    env.wb(&root)
        .args(["repo", "add", empty.to_str().unwrap(), "--name", "payments"])
        .assert()
        .failure()
        .stderr(contains("hasn't been pushed to yet").and(contains("wb repo new").not()));
    // Connected (URL recorded) but not pushed: sync skips it instead of a broken clone.
    fs::write(
        root.join("workbay.toml"),
        unconnected.replace("url = \"\"", &format!("url = \"{}\"", empty.display())),
    )
    .unwrap();
    env.wb(&root)
        .arg("sync")
        .assert()
        .success()
        .stderr(contains("payments: not pushed to yet"));
    assert!(!root.join("repos/payments").exists());
}

#[test]
fn connecting_keeps_the_default_branch_repo_new_recorded() {
    let env = Env::new();
    let root = new_repo_with_work(&env);
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    let repo = root.join("repos/payments");
    env.git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    // Only the task branch pushed, and the host made it its default.
    env.git(
        &root.join("worktrees/payments/api"),
        &["push", "-q", "-u", "origin", "HEAD"],
    );
    env.git(&remote, &["symbolic-ref", "HEAD", "refs/heads/tester/api"]);
    let branch = env.git(&repo, &["branch", "--show-current"]);
    env.wb(&root)
        .args([
            "repo",
            "add",
            remote.to_str().unwrap(),
            "--name",
            "payments",
        ])
        .assert()
        .success();
    let manifest = read(&root.join("workbay.toml"));
    assert!(
        manifest.contains(&format!("default_branch = \"{}\"", branch.trim())),
        "{manifest}"
    );
}

#[test]
fn a_remote_not_named_origin_leaves_a_repo_local_only() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["repo", "new", "payments"])
        .assert()
        .success();
    let remote = env.path().join("hosted/payments.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    env.git(
        &root.join("repos/payments"),
        &["remote", "add", "github", remote.to_str().unwrap()],
    );
    assert!(
        env.stdout(&root, &["status", "--offline"])
            .contains("local only")
    );
    env.wb(&root)
        .args(["worktree", "new", "payments", "api"])
        .assert()
        .success()
        .stderr(contains("git push -u origin").not());
}
