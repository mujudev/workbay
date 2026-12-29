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
        .stderr(contains("has 2 decisions").and(contains("--split-decisions")));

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

/// `wb doctor`'s stdout in `root`, which must exit with `success`.
fn doctor(env: &Env, root: &Path, args: &[&str], success: bool) -> String {
    let output = env.wb(root).arg("doctor").args(args).output().unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn doctor_checks_typed_documents() {
    let env = Env::new();
    let root = env.workspace("demo");
    let report = doctor(&env, &root, &[], true);
    assert!(report.contains("0 typed documents"), "{report}");

    new_doc(&env, &root, &["decision", "Use Postgres"]);
    // Written, not just created: a complete decision has nothing to report.
    let decision = root.join("notes/decisions/0001-use-postgres.md");
    let mut text = read(&decision);
    for (scaffold, written) in [
        (
            "What forced a choice: the problem, the constraints, and what we knew at the time.",
            "We need a database.",
        ),
        ("What we chose, in a sentence or two.", "Postgres."),
        (
            "- **Option:** why we didn't pick it.",
            "- **SQLite:** one writer.",
        ),
        (
            "What gets easier, what gets harder, and what would tell us this was wrong.",
            "Ops gets harder.",
        ),
    ] {
        text = text.replace(scaffold, written);
    }
    fs::write(&decision, text).unwrap();
    env.git(&root, &["add", "notes/decisions"]);
    env.git(&root, &["commit", "-qm", "notes: decision"]);
    new_doc(&env, &root, &["runbook", "Rotate keys"]);
    fs::write(root.join("notes/research/loose.md"), "# Loose notes\n").unwrap();
    fs::write(
        root.join("notes/specs/wrong-type.md"),
        "---\ntype: decision\nstatus: draft\ncreated: 2026-01-02\n---\n# Spec\n",
    )
    .unwrap();
    fs::write(
        root.join("notes/plans/2026-01-01-broken.md"),
        "---\nstatus: [\n---\n# Broken\n",
    )
    .unwrap();
    // A free-form note outside the type directories needs nothing.
    fs::write(root.join("notes/scratch.md"), "just thinking\n").unwrap();

    let report = doctor(&env, &root, &[], true);
    for expected in [
        "warn  notes/research/loose.md: no frontmatter",
        "warn  notes/runbooks/rotate-keys.md: `owner` is empty",
        "warn  notes/specs/wrong-type.md: `type: decision`, but it's in notes/specs/",
        "warn  notes/plans/2026-01-01-broken.md: invalid YAML frontmatter",
    ] {
        assert!(report.contains(expected), "no {expected:?} in:\n{report}");
    }
    assert!(!report.contains("0001-use-postgres"), "{report}");
    assert!(!report.contains("scratch.md"), "{report}");
    // No type is strict in the default template, so --strict changes nothing.
    doctor(&env, &root, &["--strict"], true);
}

#[test]
fn doctor_strict_fails_on_gaps_in_strict_types() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        "extends = \"default\"\n[types.decision]\nstrict = true\n",
        &[],
    );
    fs::write(root.join("notes/decisions/0001-loose.md"), "# Loose\n").unwrap();
    fs::write(root.join("notes/research/loose.md"), "# Loose\n").unwrap();
    let report = doctor(&env, &root, &[], true);
    assert!(
        report.contains("warn  notes/decisions/0001-loose.md: no frontmatter"),
        "{report}"
    );
    let report = doctor(&env, &root, &["--strict"], false);
    assert!(
        report.contains("FAIL  notes/decisions/0001-loose.md: no frontmatter"),
        "{report}"
    );
    assert!(report.contains("warn  notes/research/loose.md"), "{report}");
}

#[test]
fn doctor_finds_broken_links() {
    let env = Env::new();
    let root = env.workspace("demo");
    fs::write(
        root.join("notes/index.md"),
        "- [plan](plans/TEMPLATE.md)\n\
         - [gone](plans/gone.md#step)\n\
         - [web](https://example.com/missing.md)\n\
         - [clone](../repos/api/README.md)\n\
         - [escape](../../outside.md)\n\
         ```\n[example](not-checked.md)\n```\n",
    )
    .unwrap();
    let readme = read(&root.join("README.md"));
    fs::write(
        root.join("README.md"),
        format!("{readme}\nSee [notes](notes/index.md) and [x](/nope.md).\n"),
    )
    .unwrap();
    let report = doctor(&env, &root, &[], true);
    for expected in [
        "notes/index.md: broken link: plans/gone.md#step doesn't exist",
        "notes/index.md: the link to ../../outside.md points outside the workspace",
        "README.md: broken link: /nope.md doesn't exist",
    ] {
        assert!(report.contains(expected), "no {expected:?} in:\n{report}");
    }
    for unexpected in [
        "TEMPLATE.md",
        "example.com",
        "repos/api",
        "not-checked",
        "notes/index.md doesn't",
    ] {
        assert!(!report.contains(unexpected), "{unexpected:?} in:\n{report}");
    }
}

#[test]
fn doctor_warns_about_files_that_dont_belong_in_the_workspace_repo() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let root = env.workspace("demo");
    fs::write(
        root.join("notes/deploy.pem"),
        "-----BEGIN PRIVATE KEY-----\n",
    )
    .unwrap();
    // Gitignored by the template: git can't see it, so it's fine.
    fs::write(root.join("notes/.env"), "TOKEN=x\n").unwrap();
    let mut binary = vec![0_u8; 1024 * 1024 + 1];
    binary[0] = 0x7f;
    fs::write(root.join("notes/dump.bin"), &binary).unwrap();
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(root.join("assets/video.bin"), &binary).unwrap();
    symlink("/etc/hosts", root.join("notes/hosts")).unwrap();
    fs::write(root.join("AGENTS.md"), "x".repeat(40_001)).unwrap();

    let report = doctor(&env, &root, &[], true);
    for expected in [
        "notes/deploy.pem: looks like it holds secrets",
        "notes/dump.bin: a 1.0 MB binary file outside assets/",
        "notes/hosts: a symlink",
        "AGENTS.md: 40001 characters",
    ] {
        assert!(report.contains(expected), "no {expected:?} in:\n{report}");
    }
    assert!(!report.contains("notes/.env"), "{report}");
    assert!(!report.contains("assets/video.bin"), "{report}");
}

#[test]
fn doctor_reports_plans_that_dont_fit_the_plan_format() {
    let env = Env::new();
    let root = env.workspace("demo");
    fs::write(
        root.join("notes/plans/2026-01-01-x.md"),
        "---\nstatus: active\ncreated: 2026-01-01\nupdated: 2026-01-01\nrepos: api\n---\n# X\n",
    )
    .unwrap();
    let report = doctor(&env, &root, &[], true);
    assert!(
        report.contains("warn  notes/plans/2026-01-01-x.md: "),
        "{report}"
    );
}

#[test]
fn doctor_doesnt_follow_symlinks_or_flag_what_workbay_and_lfs_keep() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let root = env.workspace("demo");
    // notes/ is a link to somewhere else, with a broken link inside.
    let outside = env.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("a.md"), "[gone](gone.md)\n").unwrap();
    fs::rename(root.join("notes"), env.path().join("old-notes")).unwrap();
    symlink(&outside, root.join("notes")).unwrap();
    // Large binaries workbay keeps in its baseline, and ones in Git LFS.
    let mut binary = vec![0_u8; 1024 * 1024 + 1];
    binary[0] = 0x7f;
    fs::create_dir_all(root.join(".workbay/baseline/assets")).unwrap();
    fs::write(root.join(".workbay/baseline/assets/logo.bin"), &binary).unwrap();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs/demo.mp4"), &binary).unwrap();
    fs::write(
        root.join(".gitattributes"),
        "*.mp4 filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();

    let report = doctor(&env, &root, &[], true);
    assert!(!report.contains("gone.md"), "{report}");
    assert!(report.contains("notes: a symlink"), "{report}");
    assert!(!report.contains("logo.bin"), "{report}");
    assert!(!report.contains("demo.mp4"), "{report}");
}

#[test]
fn doctor_and_brief_flag_template_text_left_in_an_active_plan() {
    let env = Env::new();
    let root = env.workspace_with_repo(&env.upstream("app"), &[]);
    let plan = PathBuf::from(env.stdout(&root, &["plan", "new", "Fix login"]).trim());
    env.wb(&root)
        .args(["worktree", "new", "app", "fix", "--plan", "fix-login"])
        .assert()
        .success();
    let report = doctor(&env, &root, &[], true);
    assert!(
        report.contains("still has the template's text in Goal, Context, Approach, Steps"),
        "{report}"
    );
    let text = read(&plan).replace(
        "What \"done\" means, in terms someone could check.",
        "Logins work with SSO.",
    );
    fs::write(&plan, text).unwrap();
    let brief = env.stdout(&root.join("worktrees/app/fix"), &["brief"]);
    assert!(
        brief.contains("template's text in Context, Approach, Steps"),
        "{brief}"
    );
    // A draft is allowed to be unfinished.
    env.wb(&root)
        .args(["plan", "set", "fix-login", "status=draft"])
        .assert()
        .success();
    assert!(!doctor(&env, &root, &[], true).contains("template's text"));
}

#[test]
fn commands_that_write_workspace_files_say_how_to_commit_them() {
    let env = Env::new();
    let root = env.workspace("demo");
    env.wb(&root)
        .args(["new", "decision", "Use Postgres"])
        .assert()
        .success()
        .stderr(contains(
            "git -C \"$(wb root)\" add -- notes/decisions/0001-use-postgres.md && git -C \"$(wb root)\" commit -m 'notes: use-postgres' -- notes/decisions/0001-use-postgres.md",
        ));
    env.wb(&root)
        .args(["repo", "add", env.upstream("app").to_str().unwrap()])
        .assert()
        .success()
        .stderr(contains(
            "commit -m 'workspace: add repo app' -- workbay.toml",
        ));
}

const AGENTS_V1: &str = "# Agents\n\nRule one.\n\nA.\n\nB.\n\nC.\n\nRule two.\n";

/// A workspace from a template of yours whose AGENTS.md is `AGENTS_V1`.
fn workspace_with_own_agents(env: &Env) -> PathBuf {
    workspace_from(
        env,
        "extends = \"default\"\n",
        &[("files/AGENTS.md", AGENTS_V1)],
    )
}

#[test]
fn upgrade_applies_template_changes_to_files_nobody_edited() {
    let env = Env::new();
    let root = workspace_with_own_agents(&env);
    env.template(
        "mine",
        "extends = \"default\"\n",
        &[("files/AGENTS.md", &format!("{AGENTS_V1}\nRule three.\n"))],
    );
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("updated   AGENTS.md (unedited)"));
    assert!(read(&root.join("AGENTS.md")).contains("Rule three."));
    assert!(!root.join(".workbay/upgrade.diff").exists());
}

#[test]
fn upgrade_diff_applies_with_git_apply() {
    let env = Env::new();
    let root = workspace_with_own_agents(&env);
    // The workspace edits the top; the template changes the bottom.
    fs::write(
        root.join("AGENTS.md"),
        AGENTS_V1.replace("Rule one.", "Rule one, ours."),
    )
    .unwrap();
    env.template(
        "mine",
        "extends = \"default\"\n",
        &[(
            "files/AGENTS.md",
            &AGENTS_V1.replace("Rule two.", "Rule two, changed."),
        )],
    );
    env.wb(&root).arg("upgrade").assert().success();
    let diff = read(&root.join(".workbay/upgrade.diff"));
    assert!(diff.contains("git apply"), "{diff}");
    env.git(&root, &["apply", ".workbay/upgrade.diff"]);
    let agents = read(&root.join("AGENTS.md"));
    assert!(
        agents.contains("Rule one, ours.") && agents.contains("Rule two, changed."),
        "{agents}"
    );
}

#[test]
fn upgrade_lists_document_type_changes() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        CLIPPING,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    env.template(
        "mine",
        &format!("{CLIPPING}strict = true\n"),
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    env.wb(&root).arg("upgrade").assert().success().stdout(
        contains("type      clipping: strict false -> true").and(contains("0.3.1 to mine").not()),
    );
}

#[test]
fn a_missing_template_says_where_templates_come_from() {
    let env = Env::new();
    env.wb(&env.path())
        .args(["init", "demo", "--template", "team"])
        .assert()
        .failure()
        .stderr(contains("templates/team").and(contains("git clone")));
}

#[test]
fn git_apply_never_replaces_a_workspaces_own_copy() {
    let env = Env::new();
    let root = workspace_with_own_agents(&env);
    // No baseline: the diff shows the workspace's copy against the template's.
    fs::remove_dir_all(root.join(".workbay/baseline")).unwrap();
    let ours = AGENTS_V1.replace("Rule one.", "Rule one, ours.");
    fs::write(root.join("AGENTS.md"), &ours).unwrap();
    env.wb(&root).arg("upgrade").assert().success();
    let diff = read(&root.join(".workbay/upgrade.diff"));
    assert!(diff.contains("AGENTS.md"), "{diff}");
    let _ = std::process::Command::new("git")
        .current_dir(&root)
        .args(["apply", ".workbay/upgrade.diff"])
        .output()
        .unwrap();
    assert_eq!(read(&root.join("AGENTS.md")), ours);
}

#[test]
fn doctor_marks_gaps_that_would_fail_strict() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        "extends = \"default\"\n[types.decision]\nstrict = true\n",
        &[],
    );
    fs::write(root.join("notes/decisions/0001-loose.md"), "# Loose\n").unwrap();
    let report = doctor(&env, &root, &[], true);
    assert!(
        report.contains("no frontmatter") && report.contains("(fails `wb doctor --strict`)"),
        "{report}"
    );
}

#[test]
fn plan_show_marks_worktrees_that_arent_here() {
    let env = Env::new();
    let root = env.workspace("demo");
    let plan = PathBuf::from(env.stdout(&root, &["plan", "new", "Fix login"]).trim());
    let text = read(&plan)
        .replace("repo: <repo>", "repo: app")
        .replace("branch: <branch>", "branch: sam/fix")
        .replace(
            "worktree: worktrees/<repo>/<topic>",
            "worktree: worktrees/app/fix",
        );
    fs::write(&plan, text).unwrap();
    env.wb(&root)
        .args(["plan", "show", "fix-login"])
        .assert()
        .success()
        .stdout(contains("worktrees/app/fix (not here)"));
}

#[test]
fn doctor_flags_documents_not_committed() {
    let env = Env::new();
    let root = env.workspace("demo");
    new_doc(&env, &root, &["decision", "Use Postgres"]);
    let report = doctor(&env, &root, &[], true);
    assert!(
        report.contains("notes/decisions/0001-use-postgres.md: not committed"),
        "{report}"
    );
}

#[test]
fn uncommitted_documents_are_flagged_wherever_their_type_lives() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        "extends = \"default\"\n[types.adr]\ndir = \"docs/adr\"\nfile_name = \"{number}-{slug}\"\n",
        &[(
            "files/docs/adr/TEMPLATE.md",
            "---\ntype: adr\n---\n\n# Title\n",
        )],
    );
    new_doc(&env, &root, &["adr", "Use Postgres"]);
    let report = doctor(&env, &root, &[], true);
    assert!(
        report.contains("docs/adr/0001-use-postgres.md: not committed"),
        "{report}"
    );
}

#[test]
fn doctor_flags_untouched_scaffolds_and_accepted_documents_nobody_owns() {
    let env = Env::new();
    let root = env.workspace("demo");
    let path = PathBuf::from(
        env.stdout(&root, &["new", "decision", "Plain JSON health response"])
            .trim(),
    );
    // A draft isn't written yet: only documents past it are checked.
    env.wb(&root)
        .args(["new", "spec", "Search"])
        .assert()
        .success();
    env.wb(&root)
        .arg("doctor")
        .assert()
        .stdout(contains("search.md: still has").not());
    let relative = "notes/decisions/0001-plain-json-health-response.md";
    env.wb(&root).arg("doctor").assert().stdout(contains(format!(
        "{relative}: still has its scaffold's text in Context, Decision, Alternatives, Consequences"
    )));

    // Filled in and accepted, but nobody owns the call.
    fs::write(
        &path,
        "---\ntype: decision\nstatus: accepted\ncreated: 2026-12-29\nowner:\n---\n\n\
         # Plain JSON health response\n\n## Context\n\nWe needed one.\n\n## Decision\n\n\
         Plain JSON.\n",
    )
    .unwrap();
    env.wb(&root)
        .arg("doctor")
        .assert()
        .stdout(contains("accepted, but `owner` is empty").and(contains("scaffold's text").not()));
}

#[test]
fn doctor_flags_the_template_scope_line() {
    let env = Env::new();
    let root = env.workspace("demo");
    // AGENTS.md is the user's to approve, so agents are told to propose the line.
    env.wb(&root).arg("doctor").assert().stdout(
        contains("AGENTS.md: the Scope line is still the template's")
            .and(contains("agents propose it to the user")),
    );
    let agents = read(&root.join("AGENTS.md")).replace(
        "One line describing what belongs in this workspace and what doesn't.",
        "The billing services and their docs; not the web app.",
    );
    fs::write(root.join("AGENTS.md"), agents).unwrap();
    env.wb(&root)
        .arg("doctor")
        .assert()
        .stdout(contains("Scope line").not());
}

#[test]
fn new_list_shows_required_fields_and_strictness() {
    let env = Env::new();
    let spec = format!("{CLIPPING}required = [\"created\", \"title\"]\nstrict = true\n");
    let root = workspace_from(
        &env,
        &spec,
        &[("files/notes/clippings/TEMPLATE.md", CLIPPING_SCAFFOLD)],
    );
    env.wb(&root)
        .args(["new", "--list"])
        .assert()
        .success()
        .stdout(contains("REQUIRED").and(contains("created, title (strict)")));
}

#[test]
fn template_show_marks_overridden_and_inherited_files() {
    let env = Env::new();
    env.template(
        "mine",
        "extends = \"default\"\n",
        &[
            ("files/AGENTS.md.jinja", "# {{ name }}\n"),
            ("files/notes/meetings/README.md", "Meetings.\n"),
        ],
    );
    env.wb(&env.path())
        .args(["template", "show", "mine"])
        .assert()
        .success()
        .stdout(
            contains("  AGENTS.md  (own, overrides default)")
                .and(contains("  notes/meetings/README.md  (own)"))
                .and(contains("  README.md  (from default)"))
                .and(contains("  CLAUDE.md  [claude]  (from default)")),
        );
    // A template of yours named like the built-in one it extends: still told apart.
    env.template(
        "default",
        "extends = \"default\"\n",
        &[("files/notes/meetings/README.md", "Meetings.\n")],
    );
    env.wb(&env.path())
        .args(["template", "show", "default"])
        .assert()
        .success()
        .stdout(
            contains("  notes/meetings/README.md  (own)")
                .and(contains("  README.md  (from default)")),
        );
}

#[test]
fn slugs_drop_apostrophes() {
    let env = Env::new();
    let root = env.workspace("demo");
    let path = env.stdout(&root, &["new", "decision", "Use banker's rounding"]);
    assert!(
        path.trim()
            .ends_with("notes/decisions/0001-use-bankers-rounding.md"),
        "{path}"
    );
}
