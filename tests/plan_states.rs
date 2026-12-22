//! Plan states worked out from plans and git, in `wb status --by-plan` and `wb brief`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use support::{Env, read};

fn new_plan(env: &Env, root: &Path, title: &str) -> PathBuf {
    PathBuf::from(env.stdout(root, &["plan", "new", title]).trim())
}

/// Sets frontmatter fields, and with `old`, dates the plan and its log entries in 2020.
fn edit_plan(path: &Path, fields: &[(&str, &str)], old: bool) {
    let mut text = String::new();
    for line in read(path).lines() {
        let mut line = line.to_owned();
        for (key, value) in fields {
            if line.starts_with(&format!("{key}:")) {
                line = format!("{key}: {value}");
            }
        }
        if old && (line.starts_with("updated:") || line.starts_with("- 20")) {
            line = match line.split_once(':') {
                Some(("updated", _)) => "updated: 2020-01-01".to_owned(),
                _ => format!("- 2020-01-01{}", &line[12..]),
            };
        }
        text.push_str(&line);
        text.push('\n');
    }
    fs::write(path, text).unwrap();
}

#[test]
fn status_by_plan_shows_what_each_plan_needs() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = |title: &str, fields: &[(&str, &str)], old: bool, worktree: Option<&str>| {
        let path = new_plan(&env, &root, title);
        if let Some(name) = worktree {
            let slug = title.to_lowercase().replace(' ', "-");
            env.wb(&root)
                .args(["worktree", "new", "app", name, "--plan", &slug])
                .assert()
                .success();
        }
        edit_plan(&path, fields, old);
    };
    plan(
        "Needs me",
        &[("status", "active"), ("waiting_on", "you")],
        false,
        None,
    );
    plan("In review", &[("status", "active")], false, Some("review"));
    plan("Stuck", &[("status", "blocked")], false, None);
    plan(
        "On ci",
        &[("status", "active"), ("waiting_on", "ci")],
        false,
        None,
    );
    plan("Forgotten", &[("status", "active")], true, None);
    // Old notes, but a commit today: not idle.
    plan("Busy", &[("status", "active")], true, Some("busy"));
    let busy = root.join("worktrees/app/busy");
    fs::write(busy.join("work.txt"), "work\n").unwrap();
    env.git(&busy, &["add", "work.txt"]);
    env.git(&busy, &["commit", "-qm", "work"]);
    plan("Rough idea", &[], false, None);
    env.wb(&root)
        .args(["worktree", "new", "app", "stray"])
        .assert()
        .success();
    let gh = env.fake_gh(&[("tester/review", "#7 OPEN")]);

    let output = env
        .wb(&root)
        .args(["status", "--by-plan", "--json"])
        .env("WORKBAY_GH", &gh)
        .output()
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let states: Vec<(String, String)> = json["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|plan| {
            (
                plan["title"].as_str().unwrap().to_owned(),
                plan["state"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let expected = [
        ("Needs me", "waiting_on_you"),
        ("In review", "ready_for_review"),
        // Same state: by file name.
        ("On ci", "blocked"),
        ("Stuck", "blocked"),
        ("Forgotten", "idle"),
        ("Busy", "active"),
        ("Rough idea", "draft"),
    ];
    assert_eq!(
        states,
        expected.map(|(title, state)| (title.to_owned(), state.to_owned())),
        "{json}"
    );
    let review = &json["plans"][1];
    assert_eq!(
        review["worktrees"][0]["path"], "worktrees/app/review",
        "{json}"
    );
    assert_eq!(review["worktrees"][0]["pull_request"], "#7 OPEN", "{json}");
    assert_eq!(json["plans"][4]["last_activity"], "2020-01-01", "{json}");
    let unclaimed = json["unclaimed"].as_array().unwrap();
    assert_eq!(unclaimed.len(), 1, "{json}");
    assert_eq!(unclaimed[0]["path"], "worktrees/app/stray", "{json}");

    // The table says the same, most urgent first.
    let text = env.stdout(&root, &["status", "--by-plan", "--offline"]);
    let needs_me = text.find("waiting on you").unwrap();
    let forgotten = text.find("idle").unwrap();
    assert!(needs_me < forgotten, "{text}");
    assert!(text.contains("worktrees/app/stray"), "{text}");
    assert!(
        !text.contains('\u{1b}'),
        "styling in piped output: {text:?}"
    );
}

#[test]
fn idle_days_come_from_the_config() {
    let env = Env::new();
    env.write_config("[plans]\nidle_days = 0\n");
    let root = env.workspace("demo");
    let path = new_plan(&env, &root, "Forgotten");
    edit_plan(&path, &[("status", "active")], true);
    let json = env.json(&root, &["status", "--by-plan", "--json", "--offline"]);
    assert_eq!(
        json["plans"][0]["state"], "active",
        "0 turns idle off: {json}"
    );
}

#[test]
fn brief_shows_each_plans_state() {
    let env = Env::new();
    let root = env.workspace("demo");
    let path = new_plan(&env, &root, "Needs me");
    edit_plan(&path, &[("status", "active"), ("waiting_on", "you")], false);
    let brief = env.stdout(&root, &["brief"]);
    assert!(brief.contains("[waiting on you, updated "), "{brief}");
}
