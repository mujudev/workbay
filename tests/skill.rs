//! `wb skill`: printing and installing the Agent Skill, and `wb doctor`'s check of it.

mod support;

use std::fs;
use std::path::Path;

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

fn repo_skill() -> String {
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/workbay/SKILL.md"))
}

fn help_all(env: &Env) -> String {
    env.stdout(&env.path(), &["help", "--all"])
}

#[test]
fn show_prints_the_skill() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["skill", "show"])
        .assert()
        .success()
        .stdout(repo_skill());
}

#[test]
fn install_writes_the_skill_for_claude_code_and_other_agents() {
    let env = Env::new();
    let home = env.path().join("home");
    let claude = home.join(".claude/skills/workbay");
    let agents = home.join(".agents/skills/workbay");
    let paths = format!(
        "{}\n{}\n",
        claude.join("SKILL.md").display(),
        agents.join("SKILL.md").display()
    );
    env.wb(&env.path())
        .args(["skill", "install"])
        .assert()
        .success()
        .stdout(paths.clone());
    for dir in [&claude, &agents] {
        assert_eq!(read(&dir.join("SKILL.md")), repo_skill());
        assert_eq!(read(&dir.join("references/commands.md")), help_all(&env));
    }

    // Installing again replaces the files, so it's how you update.
    fs::write(claude.join("SKILL.md"), "old\n").unwrap();
    env.wb(&env.path())
        .args(["skill", "install"])
        .assert()
        .success()
        .stdout(paths);
    assert_eq!(read(&claude.join("SKILL.md")), repo_skill());
}

#[test]
fn install_follows_claude_config_dir_and_target() {
    let env = Env::new();
    let config = env.path().join("claude-config");
    env.wb(&env.path())
        .env("CLAUDE_CONFIG_DIR", &config)
        .args(["skill", "install", "--target", "claude"])
        .assert()
        .success()
        .stdout(format!(
            "{}\n",
            config.join("skills/workbay/SKILL.md").display()
        ));
    assert!(!env.path().join("home/.claude").exists());
    assert!(!env.path().join("home/.agents").exists());
}

#[test]
fn install_project_writes_into_the_current_directory() {
    let env = Env::new();
    let project = env.path().join("project");
    fs::create_dir(&project).unwrap();
    env.wb(&project)
        .args(["skill", "install", "--project"])
        .assert()
        .success();
    assert_eq!(
        read(&project.join(".claude/skills/workbay/SKILL.md")),
        repo_skill()
    );
    assert_eq!(
        read(&project.join(".agents/skills/workbay/SKILL.md")),
        repo_skill()
    );
    assert!(!env.path().join("home/.claude").exists());
}

#[test]
fn install_project_refuses_a_symlink() {
    let env = Env::new();
    let project = env.path().join("project");
    let elsewhere = env.path().join("elsewhere");
    fs::create_dir_all(project.join(".claude")).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, project.join(".claude/skills")).unwrap();
    env.wb(&project)
        .args(["skill", "install", "--project", "--target", "claude"])
        .assert()
        .failure()
        .stderr(contains(".claude/skills is a symlink"));
    assert!(fs::read_dir(&elsewhere).unwrap().next().is_none());
}

#[test]
fn init_suggests_the_skill_only_when_none_is_installed() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["skill", "install", "--target", "claude"])
        .assert()
        .success();
    env.wb(&env.path())
        .args(["init", "demo"])
        .assert()
        .success()
        .stderr(contains("wb skill install").not());
}

#[test]
fn doctor_reports_whether_the_skill_is_current() {
    let env = Env::new();
    env.wb(&env.path())
        .arg("doctor")
        .assert()
        // Information, not an "ok": nothing is installed.
        .stdout(contains("info  no agent skill installed"));

    env.wb(&env.path())
        .args(["skill", "install", "--target", "claude"])
        .assert()
        .success();
    env.wb(&env.path())
        .arg("doctor")
        .assert()
        .stdout(contains("agent skill for Claude Code is current"));

    let skill = env.path().join("home/.claude/skills/workbay/SKILL.md");
    fs::write(&skill, "an older version\n").unwrap();
    env.wb(&env.path())
        .arg("doctor")
        .assert()
        .stdout(contains("doesn't match wb").and(contains("run `wb skill install`")));
}
