//! Document types and `wb new`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

const CLIPPING: &str = "description = \"mine\"\n\
    extends = \"default\"\n\
    \n\
    [types.clipping]\n\
    description = \"What we found out\"\n\
    dir = \"notes/clippings\"\n";

const CLIPPING_SCAFFOLD: &str = "---\n\
    title: Title\n\
    created: YYYY-MM-DD\n\
    ---\n\
    \n\
    # Title\n\
    \n\
    Sources:\n";

/// A workspace made from a template of yours, `mine`, with `spec` and `files`.
fn workspace_from(env: &Env, spec: &str, files: &[(&str, &str)]) -> PathBuf {
    env.template("mine", spec, files);
    env.wb(&env.path())
        .args(["init", "demo", "--template", "mine", "--without", "claude"])
        .assert()
        .success();
    env.path().join("demo")
}

fn new_doc(env: &Env, root: &Path, args: &[&str]) -> PathBuf {
    let mut all = vec!["new"];
    all.extend(args);
    PathBuf::from(env.stdout(root, &all).trim())
}

#[test]
fn new_documents_start_from_their_type_scaffold() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    let doc = new_doc(
        &env,
        &root,
        &[
            "clipping",
            "Prior art: caching",
            "--task",
            "https://t.example/1",
        ],
    );
    assert!(
        doc.starts_with(root.join("notes/clippings")),
        "{}",
        doc.display()
    );
    let name = doc.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.ends_with("-prior-art-caching.md"), "{name}");
    let text = read(&doc);
    assert!(text.contains("title: \"Prior art: caching\"\n"), "{text}");
    assert!(text.contains("\n# Prior art: caching\n"), "{text}");
    assert!(text.contains("task: https://t.example/1\n"), "{text}");
    assert!(!text.contains("YYYY-MM-DD"), "{text}");
    assert!(
        text.contains(&format!("created: {}\n", &name[..10])),
        "{text}"
    );

    env.wb(&root)
        .args(["new", "clipping", "Prior art: caching"])
        .assert()
        .failure()
        .stderr(contains("already exists"));
}

#[test]
fn wb_plan_new_is_wb_new_plan() {
    let env = Env::new();
    let root = env.workspace("demo");
    let via_new = new_doc(&env, &root, &["plan", "Fix login"]);
    let via_plan = PathBuf::from(env.stdout(&root, &["plan", "new", "Fix logout"]).trim());
    assert_eq!(via_new.parent(), via_plan.parent());
    assert_eq!(
        read(&via_new).replace("Fix login", "T"),
        read(&via_plan).replace("Fix logout", "T")
    );
    env.wb(&root)
        .args(["plan", "show", "fix-login"])
        .assert()
        .success()
        .stdout(contains("status: draft"));
}

#[test]
fn numbered_types_count_up_from_existing_documents() {
    let env = Env::new();
    let spec = "extends = \"default\"\n\
        [types.decision]\n\
        dir = \"notes/decisions\"\n\
        file_name = \"{number}-{slug}\"\n";
    let root = workspace_from(
        &env,
        spec,
        &[("files/notes/decisions/TEMPLATE.md", "# Title\n")],
    );
    let first = new_doc(&env, &root, &["decision", "Use Postgres"]);
    assert!(first.ends_with("notes/decisions/0001-use-postgres.md"));
    fs::write(root.join("notes/decisions/0041-imported.md"), "# Old\n").unwrap();
    let next = new_doc(&env, &root, &["decision", "Drop Redis"]);
    assert!(next.ends_with("notes/decisions/0042-drop-redis.md"));
}

#[test]
fn types_are_listed_and_unknown_ones_name_the_known_ones() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    let listed = env.json(&root, &["new", "--list", "--json"]);
    assert_eq!(listed["schema_version"], 1);
    let names: Vec<&str> = listed["types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"clipping") && names.contains(&"plan"),
        "{names:?}"
    );
    let clipping = listed["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "clipping")
        .unwrap();
    assert_eq!(clipping["scaffold"], "notes/clippings/TEMPLATE.md");
    assert_eq!(clipping["file_name"], "{date}-{slug}");
    env.wb(&root)
        .args(["new", "--list"])
        .assert()
        .success()
        .stdout(contains("clipping").and(contains("notes/clippings/")));
    env.wb(&root)
        .args(["new", "memo", "Hello"])
        .assert()
        .failure()
        .stderr(contains("no document type 'memo'").and(contains("clipping, decision, plan")));
}

#[test]
fn the_workspace_keeps_its_types_without_the_template() {
    let env = Env::new();
    let template = env.template(
        "mine",
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    env.wb(&env.path())
        .args(["init", "demo", "--template", "mine", "--without", "claude"])
        .assert()
        .success();
    let root = env.path().join("demo");
    // A teammate's clone, on a machine without the template.
    fs::remove_dir_all(template).unwrap();
    new_doc(&env, &root, &["clipping", "Still works"]);
}

#[test]
fn a_workspace_from_before_types_has_plans_until_it_upgrades() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    // What an older workbay recorded: no types.
    let state = root.join(".workbay/state.toml");
    let text = read(&state);
    let old = &text[..text.find("[types").unwrap()];
    fs::write(&state, old).unwrap();

    new_doc(&env, &root, &["plan", "Still works"]);
    env.wb(&root)
        .args(["new", "clipping", "Not yet"])
        .assert()
        .failure()
        .stderr(contains("`wb upgrade`"));
    env.wb(&root).arg("upgrade").assert().success();
    new_doc(&env, &root, &["clipping", "Now it works"]);
}

#[test]
fn upgrade_adds_new_types_and_manages_their_scaffolds() {
    let env = Env::new();
    let root = workspace_from(&env, "extends = \"default\"\n", &[]);
    // The template gains a type.
    env.template(
        "mine",
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("added     notes/clippings/TEMPLATE.md"));
    new_doc(&env, &root, &["clipping", "First"]);

    // Scaffolds are the template's: an upgrade puts its version back.
    let scaffold = root.join("notes/clippings/TEMPLATE.md");
    fs::write(&scaffold, "edited here\n").unwrap();
    env.template(
        "mine",
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", "# Title\n\nv2\n")],
    );
    env.wb(&root).arg("upgrade").assert().success();
    assert_eq!(read(&scaffold), "# Title\n\nv2\n");

    // Unless the template's rules give the scaffold to the workspace.
    let spec = format!("{CLIPPING}\n[upgrade]\ninit_only = [\"notes/clippings/TEMPLATE.md\"]\n");
    env.template(
        "mine",
        &spec,
        &[("files/notes/clippings/TEMPLATE.md", "# Title\n\nv3\n")],
    );
    fs::write(&scaffold, "edited again\n").unwrap();
    env.wb(&root).arg("upgrade").assert().success();
    assert_eq!(read(&scaffold), "edited again\n");
}

#[test]
fn templates_with_bad_types_say_what_to_fix() {
    let env = Env::new();
    env.template("mine", CLIPPING, &[]);
    env.wb(&env.path())
        .args(["template", "show", "mine"])
        .assert()
        .failure()
        .stderr(contains("no scaffold").and(contains("files/notes/clippings/TEMPLATE.md")));
    env.template(
        "mine",
        "extends = \"default\"\n[types.plan]\ndir = \"plans\"\n",
        &[],
    );
    env.wb(&env.path())
        .args(["init", "demo", "--template", "mine"])
        .assert()
        .failure()
        .stderr(contains("must be notes/plans"));
    env.template(
        "mine",
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    env.wb(&env.path())
        .args(["template", "show", "mine"])
        .assert()
        .success()
        .stdout(contains("clipping: notes/clippings/  What we found out"));
}

#[test]
fn recorded_types_are_checked_before_use() {
    let env = Env::new();
    let root = env.workspace("demo");
    // The state file is workspace content: someone else's repo could point a type anywhere.
    let state = root.join(".workbay/state.toml");
    let text = read(&state).replace("dir = \"notes/plans\"", "dir = \"../outside\"");
    assert!(text.contains("../outside"), "{text}");
    fs::write(&state, text).unwrap();
    env.wb(&root)
        .args(["new", "plan", "Escape"])
        .assert()
        .failure()
        .stderr(contains("invalid document type"));
    assert!(!env.path().join("outside").exists());
}

#[test]
fn a_template_that_declares_no_types_keeps_workspace_edits_to_the_plan_scaffold() {
    let env = Env::new();
    // A standalone template: no `extends`, no [types.plan], so its plan scaffold is an
    // ordinary file the workspace owns.
    env.template(
        "mine",
        "description = \"standalone\"\n",
        &[(
            "files/notes/plans/TEMPLATE.md",
            "---\nstatus: draft\n---\n# Title\n",
        )],
    );
    env.wb(&env.path())
        .args(["init", "demo", "--template", "mine"])
        .assert()
        .success();
    let root = env.path().join("demo");
    let scaffold = root.join("notes/plans/TEMPLATE.md");
    fs::write(&scaffold, "---\nstatus: draft\n---\n# Title\n\nOurs.\n").unwrap();
    env.template(
        "mine",
        "description = \"standalone\"\n",
        &[(
            "files/notes/plans/TEMPLATE.md",
            "---\nstatus: draft\n---\n# Title\n\nv2\n",
        )],
    );
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("review    notes/plans/TEMPLATE.md"));
    assert!(read(&scaffold).contains("Ours."));
}

#[test]
fn the_default_template_has_the_default_document_set() {
    let env = Env::new();
    let root = env.workspace("demo");
    let listed = env.json(&root, &["new", "--list", "--json"]);
    let names: Vec<&str> = listed["types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "decision",
            "plan",
            "postmortem",
            "research",
            "runbook",
            "spec"
        ]
    );
    let decision = new_doc(&env, &root, &["decision", "Use Postgres"]);
    assert!(decision.ends_with("notes/decisions/0001-use-postgres.md"));
    let text = read(&decision);
    assert!(
        text.starts_with("---\ntype: decision\nstatus: proposed"),
        "{text}"
    );
    assert!(text.contains("\n# Use Postgres\n"), "{text}");
    let runbook = new_doc(&env, &root, &["runbook", "Rotate the API keys"]);
    assert!(runbook.ends_with("notes/runbooks/rotate-the-api-keys.md"));
    assert!(!read(&runbook).contains("YYYY-MM-DD"));
}

#[test]
fn a_scaffold_the_workspace_wrote_first_is_reviewed_not_replaced() {
    let env = Env::new();
    let root = workspace_from(&env, "extends = \"default\"\n", &[]);
    // The workspace keeps its own clippings scaffold before the template has the type.
    let scaffold = root.join("notes/clippings/TEMPLATE.md");
    fs::create_dir_all(scaffold.parent().unwrap()).unwrap();
    fs::write(&scaffold, "# Title\n\nOur own.\n").unwrap();
    env.template(
        "mine",
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("review    notes/clippings/TEMPLATE.md"));
    assert_eq!(read(&scaffold), "# Title\n\nOur own.\n");
    assert!(read(&root.join(".workbay/upgrade.diff")).contains("notes/clippings/TEMPLATE.md"));
}

#[test]
fn excluding_an_inherited_scaffold_leaves_out_its_type() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        "extends = \"default\"\nexclude = [\"notes/research/**\", \"notes/specs/TEMPLATE.md\"]\n",
        &[],
    );
    let listed = env.json(&root, &["new", "--list", "--json"]);
    let names: Vec<&str> = listed["types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["decision", "plan", "postmortem", "runbook"]);
    assert!(!root.join("notes/research").exists());
}

#[test]
fn documents_created_at_once_get_different_numbers() {
    let env = Env::new();
    let root = env.workspace("demo");
    let children: Vec<_> = (0..8)
        .map(|n| {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_wb"));
            cmd.current_dir(&root).env_clear().envs(env.vars());
            cmd.args(["new", "decision", &format!("Choice {n}")])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let mut numbers: Vec<String> = fs::read_dir(root.join("notes/decisions"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy()[..4].to_owned())
        .filter(|prefix| prefix != "TEMP")
        .collect();
    numbers.sort();
    let expected: Vec<String> = (1..=8).map(|n| format!("{n:04}")).collect();
    assert_eq!(numbers, expected);
}

const OLD_LOG: &str = "# Decisions

Append-only. Newest at the bottom.

```
## YYYY-MM-DD: Short title

- **Decision:** what we chose.
```

## 2026-01-02: Use Postgres

- **Decision:** Postgres.
- **Why:** we know it.

## 2026-02-03: Drop Redis

- **Decision:** no cache for now.
";

/// A default workspace that still keeps decisions in notes/decisions.md, committed.
fn workspace_with_old_log(env: &Env) -> PathBuf {
    let root = env.workspace("demo");
    fs::write(root.join("notes/decisions.md"), OLD_LOG).unwrap();
    env.git(&root, &["add", "notes/decisions.md"]);
    env.git(&root, &["commit", "-qm", "notes: decisions"]);
    root
}

#[test]
fn upgrade_splits_the_decision_log_into_files() {
    let env = Env::new();
    let root = workspace_with_old_log(&env);
    // A decision already written as a file keeps its number.
    new_doc(&env, &root, &["decision", "Pick a host"]);

    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stderr(contains("has 2 decision(s)").and(contains("--split-decisions")));

    env.wb(&root)
        .args(["upgrade", "--split-decisions", "--dry-run"])
        .assert()
        .success()
        .stdout(contains(
            "split     notes/decisions.md -> notes/decisions/0002-use-postgres.md",
        ));
    assert!(!root.join("notes/decisions/0002-use-postgres.md").exists());

    env.wb(&root)
        .args(["upgrade", "--split-decisions"])
        .assert()
        .success()
        .stdout(contains("notes/decisions/0003-drop-redis.md"));
    let postgres = read(&root.join("notes/decisions/0002-use-postgres.md"));
    assert!(
        postgres.starts_with("---\ntype: decision\nstatus: accepted"),
        "{postgres}"
    );
    assert!(postgres.contains("created: 2026-01-02\n"), "{postgres}");
    assert!(
        postgres.ends_with("# Use Postgres\n\n- **Decision:** Postgres.\n- **Why:** we know it.\n"),
        "{postgres}"
    );
    let log = read(&root.join("notes/decisions.md"));
    assert!(
        log.contains("- [Use Postgres](decisions/0002-use-postgres.md)"),
        "{log}"
    );
    assert!(
        log.contains("- [Drop Redis](decisions/0003-drop-redis.md)"),
        "{log}"
    );
    assert!(!log.contains("Short title"), "{log}");
    // The original is in git.
    assert!(
        env.git(&root, &["show", "HEAD:notes/decisions.md"])
            .contains("we know it")
    );
}

#[test]
fn splitting_refuses_a_log_git_doesnt_have() {
    let env = Env::new();
    let root = workspace_with_old_log(&env);
    fs::write(
        root.join("notes/decisions.md"),
        format!("{OLD_LOG}\n## 2026-03-04: Not committed\n"),
    )
    .unwrap();
    env.wb(&root)
        .args(["upgrade", "--split-decisions"])
        .assert()
        .failure()
        .stderr(contains("commit it first"));
    assert!(!root.join("notes/decisions/0001-use-postgres.md").exists());
    assert!(read(&root.join("notes/decisions.md")).contains("Not committed"));

    let fresh = env.path().join("fresh");
    env.wb(&env.path())
        .args(["init", "fresh"])
        .assert()
        .success();
    env.wb(&fresh)
        .args(["upgrade", "--split-decisions"])
        .assert()
        .failure()
        .stderr(contains("no notes/decisions.md to split"));
}

#[test]
fn splitting_needs_the_log_in_git() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo", "--no-git"])
        .assert()
        .success();
    let root = env.path().join("demo");
    fs::write(root.join("notes/decisions.md"), OLD_LOG).unwrap();
    env.wb(&root)
        .args(["upgrade", "--split-decisions"])
        .assert()
        .failure()
        .stderr(contains("commit it first"));
    assert_eq!(read(&root.join("notes/decisions.md")), OLD_LOG);
}

#[test]
fn split_decisions_with_the_same_name_get_different_files() {
    let env = Env::new();
    let spec =
        "extends = \"default\"\n[types.decision]\ndir = \"docs/adr\"\nfile_name = \"{slug}\"\n";
    let root = workspace_from(
        &env,
        spec,
        &[(
            "files/docs/adr/TEMPLATE.md",
            "---\nstatus: proposed\n---\n\n# Title\n",
        )],
    );
    let log = "# Decisions\n\n## 2026-01-02: Revisit caching\n\nFirst.\n\n## 2026-05-01: Revisit caching\n\nSecond.\n";
    fs::write(root.join("notes/decisions.md"), log).unwrap();
    env.git(&root, &["add", "-A"]);
    env.git(&root, &["commit", "-qm", "log"]);
    env.wb(&root)
        .args(["upgrade", "--split-decisions"])
        .assert()
        .success();
    assert!(read(&root.join("docs/adr/revisit-caching.md")).contains("First."));
    assert!(read(&root.join("docs/adr/revisit-caching-2.md")).contains("Second."));
    let pointer = read(&root.join("notes/decisions.md"));
    assert!(
        pointer.contains("(../docs/adr/revisit-caching-2.md)"),
        "{pointer}"
    );
}

#[test]
fn upgrade_never_suggests_deleting_a_decision_log() {
    let env = Env::new();
    let root = workspace_with_old_log(&env);
    // A workspace from before the template dropped the log: its baseline has it.
    fs::write(
        root.join(".workbay/baseline/notes/decisions.md"),
        "# Decisions\n",
    )
    .unwrap();
    env.wb(&root).arg("upgrade").assert().success();
    let diff = read(&root.join(".workbay/upgrade.diff"));
    assert!(diff.contains("--split-decisions"), "{diff}");
    assert!(!diff.contains("Delete it"), "{diff}");
}
