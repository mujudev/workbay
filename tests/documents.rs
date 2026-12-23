//! Document types and `wb new`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use support::{Env, read};

const RESEARCH: &str = "description = \"mine\"\n\
    extends = \"default\"\n\
    \n\
    [types.research]\n\
    description = \"What we found out\"\n\
    dir = \"notes/research\"\n";

const RESEARCH_SCAFFOLD: &str = "---\n\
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
        RESEARCH,
        &[("files/notes/research/TEMPLATE.md", RESEARCH_SCAFFOLD)],
    );
    let doc = new_doc(
        &env,
        &root,
        &[
            "research",
            "Prior art: caching",
            "--task",
            "https://t.example/1",
        ],
    );
    assert!(
        doc.starts_with(root.join("notes/research")),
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
        .args(["new", "research", "Prior art: caching"])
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
        RESEARCH,
        &[("files/notes/research/TEMPLATE.md", RESEARCH_SCAFFOLD)],
    );
    let listed = env.json(&root, &["new", "--list", "--json"]);
    assert_eq!(listed["schema_version"], 1);
    let names: Vec<&str> = listed["types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["plan", "research"]);
    assert_eq!(listed["types"][1]["scaffold"], "notes/research/TEMPLATE.md");
    assert_eq!(listed["types"][1]["file_name"], "{date}-{slug}");
    env.wb(&root)
        .args(["new", "--list"])
        .assert()
        .success()
        .stdout(contains("research").and(contains("notes/research/")));
    env.wb(&root)
        .args(["new", "memo", "Hello"])
        .assert()
        .failure()
        .stderr(contains("no document type 'memo'").and(contains("plan, research")));
}

#[test]
fn the_workspace_keeps_its_types_without_the_template() {
    let env = Env::new();
    let template = env.template(
        "mine",
        RESEARCH,
        &[("files/notes/research/TEMPLATE.md", RESEARCH_SCAFFOLD)],
    );
    env.wb(&env.path())
        .args(["init", "demo", "--template", "mine", "--without", "claude"])
        .assert()
        .success();
    let root = env.path().join("demo");
    // A teammate's clone, on a machine without the template.
    fs::remove_dir_all(template).unwrap();
    new_doc(&env, &root, &["research", "Still works"]);
}

#[test]
fn a_workspace_from_before_types_has_plans_until_it_upgrades() {
    let env = Env::new();
    let root = workspace_from(
        &env,
        RESEARCH,
        &[("files/notes/research/TEMPLATE.md", RESEARCH_SCAFFOLD)],
    );
    // What an older workbay recorded: no types.
    let state = root.join(".workbay/state.toml");
    let text = read(&state);
    let old = &text[..text.find("[types").unwrap()];
    fs::write(&state, old).unwrap();

    new_doc(&env, &root, &["plan", "Still works"]);
    env.wb(&root)
        .args(["new", "research", "Not yet"])
        .assert()
        .failure()
        .stderr(contains("`wb upgrade`"));
    env.wb(&root).arg("upgrade").assert().success();
    new_doc(&env, &root, &["research", "Now it works"]);
}

#[test]
fn upgrade_adds_new_types_and_manages_their_scaffolds() {
    let env = Env::new();
    let root = workspace_from(&env, "extends = \"default\"\n", &[]);
    // The template gains a type.
    env.template(
        "mine",
        RESEARCH,
        &[("files/notes/research/TEMPLATE.md", RESEARCH_SCAFFOLD)],
    );
    env.wb(&root)
        .arg("upgrade")
        .assert()
        .success()
        .stdout(contains("added     notes/research/TEMPLATE.md"));
    new_doc(&env, &root, &["research", "First"]);

    // Scaffolds are the template's: an upgrade puts its version back.
    let scaffold = root.join("notes/research/TEMPLATE.md");
    fs::write(&scaffold, "edited here\n").unwrap();
    env.template(
        "mine",
        RESEARCH,
        &[("files/notes/research/TEMPLATE.md", "# Title\n\nv2\n")],
    );
    env.wb(&root).arg("upgrade").assert().success();
    assert_eq!(read(&scaffold), "# Title\n\nv2\n");

    // Unless the template's rules give the scaffold to the workspace.
    let spec = format!("{RESEARCH}\n[upgrade]\ninit_only = [\"notes/research/TEMPLATE.md\"]\n");
    env.template(
        "mine",
        &spec,
        &[("files/notes/research/TEMPLATE.md", "# Title\n\nv3\n")],
    );
    fs::write(&scaffold, "edited again\n").unwrap();
    env.wb(&root).arg("upgrade").assert().success();
    assert_eq!(read(&scaffold), "edited again\n");
}

#[test]
fn templates_with_bad_types_say_what_to_fix() {
    let env = Env::new();
    env.template("mine", RESEARCH, &[]);
    env.wb(&env.path())
        .args(["template", "show", "mine"])
        .assert()
        .failure()
        .stderr(contains("no scaffold").and(contains("files/notes/research/TEMPLATE.md")));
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
        RESEARCH,
        &[("files/notes/research/TEMPLATE.md", RESEARCH_SCAFFOLD)],
    );
    env.wb(&env.path())
        .args(["template", "show", "mine"])
        .assert()
        .success()
        .stdout(contains("research: notes/research/  What we found out"));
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
