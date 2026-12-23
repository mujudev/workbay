//! Document types: the kinds of documents a workspace has (plans, decisions, ...), each
//! with a directory under the workspace, a scaffold that `wb new` copies, and the
//! frontmatter fields its documents need.
//!
//! A template defines types in `template.toml`:
//!
//! ```toml
//! [types.research]
//! description = "What we found out, with the date and source"
//! dir = "notes/research"
//! file_name = "{date}-{slug}"     # also {number}: 0001, 0002, ...
//! required = ["title", "created"]
//! strict = false                  # true: gaps are failures in strict checks
//! ```
//!
//! The scaffold is always `<dir>/TEMPLATE.md`, which the template must ship, so a
//! workspace has every scaffold it can use and edits to it are visible in git. `wb init`
//! and `wb upgrade` record the resolved types in `.workbay/state.toml`, so commands read
//! them from the workspace, not the template: a clone works without the template
//! installed.
//!
//! The plan type always exists, in `notes/plans/`, because `wb plan` and the state layer
//! depend on it; a template can change everything about it but its directory.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::{manifest, plans, state};

pub const PLAN: &str = "plan";
pub const SCAFFOLD_FILE: &str = plans::TEMPLATE_FILE;
const DEFAULT_FILE_NAME: &str = "{date}-{slug}";
const PLACEHOLDERS: [&str; 3] = ["{date}", "{slug}", "{number}"];

/// A `[types.<name>]` table as written: every field optional, so a template that
/// inherits can change one field of a type and keep the rest.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TypeSpec {
    description: Option<String>,
    dir: Option<String>,
    file_name: Option<String>,
    required: Option<Vec<String>>,
    strict: Option<bool>,
}

impl TypeSpec {
    /// Fields `other` sets replace this spec's.
    pub fn extend(&mut self, other: TypeSpec) {
        if other.description.is_some() {
            self.description = other.description;
        }
        if other.dir.is_some() {
            self.dir = other.dir;
        }
        if other.file_name.is_some() {
            self.file_name = other.file_name;
        }
        if other.required.is_some() {
            self.required = other.required;
        }
        if other.strict.is_some() {
            self.strict = other.strict;
        }
    }
}

/// A resolved document type.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DocType {
    #[serde(default)]
    pub description: String,
    /// Where its documents live, relative to the workspace root.
    pub dir: String,
    /// The file name pattern, without `.md`.
    pub file_name: String,
    /// Frontmatter fields every document of this type needs, with a value.
    #[serde(default)]
    pub required: Vec<String>,
    /// Whether gaps are failures in strict checks (they're warnings otherwise).
    #[serde(default)]
    pub strict: bool,
}

impl DocType {
    /// The scaffold's path in the workspace.
    pub fn scaffold(&self) -> String {
        format!("{}/{SCAFFOLD_FILE}", self.dir)
    }
}

pub type Types = BTreeMap<String, DocType>;

/// The plan type when a template doesn't define one.
fn builtin_plan() -> DocType {
    DocType {
        description: "A unit of work: goal, steps, and a progress log".to_owned(),
        dir: plans::PLANS_DIR.to_owned(),
        file_name: DEFAULT_FILE_NAME.to_owned(),
        required: Vec::new(),
        strict: false,
    }
}

/// The types for a workspace whose state predates document types: only plans.
pub fn builtin() -> Types {
    Types::from([(PLAN.to_owned(), builtin_plan())])
}

/// Resolves a template's type specs, checking each against `files`, the output paths of
/// the template's base files (where scaffolds must be). A type whose scaffold is in
/// `excluded` (inherited, then left out with `exclude`) is dropped: that's how a template
/// leaves out a type it inherits.
pub fn resolve(
    specs: &BTreeMap<String, TypeSpec>,
    files: &[String],
    excluded: &[String],
) -> Result<Types> {
    let mut types = builtin();
    for (name, spec) in specs {
        validate_type_name(name)?;
        let base = if name == PLAN {
            builtin_plan()
        } else {
            let Some(dir) = &spec.dir else {
                bail!("document type '{name}' needs a `dir`, like dir = \"notes/{name}\"");
            };
            DocType {
                description: String::new(),
                dir: dir.clone(),
                file_name: DEFAULT_FILE_NAME.to_owned(),
                required: Vec::new(),
                strict: false,
            }
        };
        let doc_type = DocType {
            description: spec.description.clone().unwrap_or(base.description),
            dir: spec.dir.clone().unwrap_or(base.dir),
            file_name: spec.file_name.clone().unwrap_or(base.file_name),
            required: spec.required.clone().unwrap_or(base.required),
            strict: spec.strict.unwrap_or(base.strict),
        };
        validate(name, &doc_type)?;
        types.insert(name.clone(), doc_type);
    }
    types.retain(|name, doc_type| name == PLAN || !excluded.contains(&doc_type.scaffold()));
    for (name, doc_type) in &types {
        let scaffold = doc_type.scaffold();
        if name != PLAN && !files.contains(&scaffold) {
            bail!(
                "document type '{name}' has no scaffold: add files/{scaffold} (or {scaffold}.jinja) \
                 to the template"
            );
        }
        for (other, other_type) in &types {
            if other != name && Path::new(&doc_type.dir).starts_with(&other_type.dir) {
                bail!(
                    "document types '{name}' and '{other}' share a directory ({} is inside {}); \
                     each type needs its own",
                    doc_type.dir,
                    other_type.dir
                );
            }
        }
    }
    Ok(types)
}

fn validate_type_name(name: &str) -> Result<()> {
    let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid {
        bail!(
            "document type name '{name}' must be lowercase letters, digits, and '-', starting \
             with a letter"
        );
    }
    Ok(())
}

/// Checks a type's fields. Types come from templates and from `.workbay/state.toml`,
/// which a workspace (someone else's repo, say) controls, so this runs on both.
fn validate(name: &str, doc_type: &DocType) -> Result<()> {
    let dir = Path::new(&doc_type.dir);
    let plain = !doc_type.dir.is_empty()
        && !doc_type.dir.contains('\\')
        && dir.components().all(|c| matches!(c, Component::Normal(_)));
    // Case-insensitively: on macOS and Windows, `.GIT` is `.git`.
    let first = dir
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase());
    let reserved = first.as_deref().is_some_and(|first| {
        [
            ".git",
            state::DIR_NAME,
            "repos",
            "worktrees",
            manifest::FILE_NAME,
        ]
        .contains(&first)
    });
    if !plain || reserved {
        bail!(
            "document type '{name}': dir '{}' must be a relative path in the workspace, outside \
             .git, {}, repos/, and worktrees/",
            doc_type.dir,
            state::DIR_NAME
        );
    }
    if name == PLAN && doc_type.dir != plans::PLANS_DIR {
        bail!(
            "document type 'plan': dir must be {} (`wb plan` reads plans there)",
            plans::PLANS_DIR
        );
    }
    let mut rest = doc_type.file_name.clone();
    for placeholder in PLACEHOLDERS {
        rest = rest.replace(placeholder, "x");
    }
    let has_unique_part = ["{slug}", "{number}"]
        .iter()
        .any(|p| doc_type.file_name.contains(p));
    if !has_unique_part || !plans::is_plain_name(&rest) {
        bail!(
            "document type '{name}': file_name '{}' must include {{slug}} or {{number}}, and \
             otherwise only letters, digits, '.', '_', '-', and {{date}}",
            doc_type.file_name
        );
    }
    // `{number}` is read back from existing names after this prefix, so the prefix must
    // be the same for every document.
    if let Some((before, _)) = doc_type.file_name.split_once("{number}")
        && PLACEHOLDERS.iter().any(|p| before.contains(p))
    {
        bail!(
            "document type '{name}': file_name '{}' can only have fixed text before {{number}}, \
             like \"adr-{{number}}-{{slug}}\"",
            doc_type.file_name
        );
    }
    for field in &doc_type.required {
        let valid = !field.is_empty()
            && field
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !valid {
            bail!("document type '{name}': required field '{field}' isn't a frontmatter key");
        }
    }
    Ok(())
}

/// The workspace's types, as `wb init` or `wb upgrade` last recorded them. A workspace
/// from before document types has only plans until its next upgrade. Recorded types
/// are checked again: the state file is workspace content, so it's untrusted.
pub fn for_workspace(root: &Path) -> Result<(Types, bool)> {
    let recorded = state::State::load(root)?
        .map(|state| state.types)
        .filter(|types| !types.is_empty());
    let Some(mut types) = recorded else {
        return Ok((builtin(), false));
    };
    for (name, doc_type) in &types {
        validate_type_name(name)
            .and_then(|()| validate(name, doc_type))
            .map_err(|err| {
                err.context(format!(
                    "invalid document type in {}/state.toml",
                    state::DIR_NAME
                ))
            })?;
    }
    types.entry(PLAN.to_owned()).or_insert_with(builtin_plan);
    Ok((types, true))
}

/// The file name (with `.md`) for a new document. `existing` lists the names already in
/// the type's directory, for `{number}`.
pub fn file_name(doc_type: &DocType, slug: &str, today: &str, existing: &[String]) -> String {
    let mut name = doc_type
        .file_name
        .replace("{date}", today)
        .replace("{slug}", slug);
    if let Some((prefix, _)) = doc_type.file_name.split_once("{number}") {
        let next = existing
            .iter()
            .filter_map(|file| {
                let rest = file.strip_prefix(prefix)?;
                // A dated name (2026-03-01-...) isn't number 2026.
                if rest.get(..10).is_some_and(plans::is_date) {
                    return None;
                }
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                digits.parse::<u32>().ok()
            })
            .max()
            .unwrap_or(0)
            + 1;
        name = name.replace("{number}", &format!("{next:04}"));
    }
    format!("{name}.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(dir: Option<&str>, file_name: Option<&str>) -> TypeSpec {
        TypeSpec {
            dir: dir.map(str::to_owned),
            file_name: file_name.map(str::to_owned),
            ..TypeSpec::default()
        }
    }

    fn specs(entries: &[(&str, TypeSpec)]) -> BTreeMap<String, TypeSpec> {
        entries
            .iter()
            .map(|(name, spec)| ((*name).to_owned(), spec.clone()))
            .collect()
    }

    fn files(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    fn error(specs: &BTreeMap<String, TypeSpec>, paths: &[&str]) -> String {
        format!("{:#}", resolve(specs, &files(paths), &[]).unwrap_err())
    }

    #[test]
    fn plans_always_exist_and_types_fill_in_defaults() {
        let types = resolve(&BTreeMap::new(), &[], &[]).unwrap();
        assert_eq!(types, builtin());

        let types = resolve(
            &specs(&[("research", spec(Some("notes/research"), None))]),
            &files(&["notes/research/TEMPLATE.md"]),
            &[],
        )
        .unwrap();
        assert_eq!(types["research"].file_name, "{date}-{slug}");
        assert_eq!(types["research"].scaffold(), "notes/research/TEMPLATE.md");
        assert!(types.contains_key(PLAN));
    }

    #[test]
    fn inheriting_templates_change_single_fields() {
        let mut parent = spec(Some("notes/decisions"), Some("{number}-{slug}"));
        parent.extend(TypeSpec {
            strict: Some(true),
            ..TypeSpec::default()
        });
        let types = resolve(
            &specs(&[("decision", parent)]),
            &files(&["notes/decisions/TEMPLATE.md"]),
            &[],
        )
        .unwrap();
        assert!(types["decision"].strict);
        assert_eq!(types["decision"].file_name, "{number}-{slug}");
    }

    #[test]
    fn bad_types_are_rejected_with_the_reason() {
        let scaffold = ["notes/x/TEMPLATE.md"];
        for (specs, expected) in [
            (specs(&[("x", spec(None, None))]), "needs a `dir`"),
            (specs(&[("X", spec(Some("notes/x"), None))]), "lowercase"),
            (specs(&[("x", spec(Some("../x"), None))]), "relative path"),
            (specs(&[("x", spec(Some("/abs"), None))]), "relative path"),
            (specs(&[("x", spec(Some("repos/x"), None))]), "repos/"),
            (
                specs(&[("x", spec(Some(".workbay/x"), None))]),
                "relative path",
            ),
            (
                specs(&[("plan", spec(Some("plans"), None))]),
                "must be notes/plans",
            ),
            (
                specs(&[("x", spec(Some("notes/x"), Some("{date}")))]),
                "{slug} or {number}",
            ),
            (
                specs(&[("x", spec(Some("notes/x"), Some("a b {slug}")))]),
                "file_name",
            ),
            (specs(&[("x", spec(Some("notes/y"), None))]), "no scaffold"),
            // The number comes from the text before it, so that must be fixed text.
            (
                specs(&[("x", spec(Some("notes/x"), Some("{date}-{number}")))]),
                "before {number}",
            ),
            // Case-insensitive file systems: .GIT is .git.
            (specs(&[("x", spec(Some(".GIT/x"), None))]), "relative path"),
            (
                specs(&[("x", spec(Some("Repos/x"), None))]),
                "relative path",
            ),
            (
                specs(&[("x", spec(Some("notes/plans/x"), None))]),
                "share a directory",
            ),
        ] {
            let paths = [
                scaffold[0],
                "notes/y/TEMPLATE.md",
                "notes/plans/x/TEMPLATE.md",
            ];
            let message = if expected == "no scaffold" {
                error(&specs, &[])
            } else {
                error(&specs, &paths)
            };
            assert!(
                message.contains(expected),
                "{message} (expected {expected})"
            );
        }
        let mut bad_field = spec(Some("notes/x"), None);
        bad_field.required = Some(vec!["a: b".to_owned()]);
        assert!(error(&specs(&[("x", bad_field)]), &scaffold).contains("isn't a frontmatter key"));
    }

    #[test]
    fn file_names_fill_placeholders_and_number_from_existing_files() {
        let numbered = DocType {
            file_name: "{number}-{slug}".to_owned(),
            ..builtin_plan()
        };
        assert_eq!(
            file_name(&numbered, "pick-db", "2026-01-02", &[]),
            "0001-pick-db.md"
        );
        let existing = files(&["0007-old.md", "TEMPLATE.md", "notes.md", "0003-x.md"]);
        // A dated name isn't number 2026.
        assert_eq!(
            file_name(
                &numbered,
                "a",
                "2026-01-02",
                &files(&["2026-03-01-pick-db.md"])
            ),
            "0001-a.md"
        );
        assert_eq!(
            file_name(&numbered, "next", "2026-01-02", &existing),
            "0008-next.md"
        );
        assert_eq!(
            file_name(&builtin_plan(), "fix", "2026-01-02", &[]),
            "2026-01-02-fix.md"
        );
        // A literal prefix before the number.
        let prefixed = DocType {
            file_name: "adr-{number}-{slug}".to_owned(),
            ..builtin_plan()
        };
        let existing = files(&["adr-0002-a.md", "0009-other.md"]);
        assert_eq!(
            file_name(&prefixed, "b", "2026-01-02", &existing),
            "adr-0003-b.md"
        );
    }
}
